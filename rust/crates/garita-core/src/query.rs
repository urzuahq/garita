//! The query document a harness sends on stdin (agent-cli-kit RFC-7 §3), read strictly: anything
//! garita does not accept is a usage error, so the command answers `not-run`.

use std::collections::BTreeSet;

use serde::{Deserialize, Deserializer};

use crate::ObjectId;
use crate::report::RunError;
use crate::verdict::SCHEMA;

/// The largest document garita reads; over it, the command answers `not-run`.
pub const MAX_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueryKind {
    Policy,
    Judge,
}

impl QueryKind {
    pub fn as_str(self) -> &'static str {
        match self {
            QueryKind::Policy => "policy",
            QueryKind::Judge => "judge",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryPath {
    pub path: String,
    /// The bytes the write would leave, decoded; set exactly when the entry carries `content`.
    pub content: Option<Vec<u8>>,
}

/// garita's own keys on the document: the repository pins RFC-12 §1 names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pins {
    pub git_dir: Option<String>,
    pub work_tree: Option<String>,
    pub root_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    pub query: QueryKind,
    pub base: ObjectId,
    pub person: Option<String>,
    pub paths: Vec<QueryPath>,
    pub pins: Pins,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawQuery {
    schema: u64,
    query: String,
    base: String,
    #[serde(deserialize_with = "nullable")]
    person: Option<String>,
    paths: Vec<RawPath>,
    #[serde(default, deserialize_with = "not_null")]
    git_dir: Option<String>,
    #[serde(default, deserialize_with = "not_null")]
    work_tree: Option<String>,
    #[serde(default, deserialize_with = "not_null")]
    root_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPath {
    path: String,
    #[serde(default, deserialize_with = "not_null")]
    content: Option<String>,
}

/// A key that must be present, and may be null.
fn nullable<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Option::<String>::deserialize(d)
}

/// A key that may be absent, but is never null when present.
fn not_null<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    String::deserialize(d).map(Some)
}

fn usage(message: impl Into<String>) -> RunError {
    RunError::usage(message)
}

/// Reads one query document; every key, path and value is checked before any is used.
pub fn parse(text: &str) -> Result<Query, RunError> {
    let raw: RawQuery = serde_json::from_str(text)
        .map_err(|e| usage(format!("stdin is not a query document: {e}")))?;
    if raw.schema != u64::from(SCHEMA) {
        return Err(usage(format!(
            "the query document's schema is {}; garita reads {SCHEMA}",
            raw.schema
        )));
    }
    let query = match raw.query.as_str() {
        "policy" => QueryKind::Policy,
        "judge" => QueryKind::Judge,
        other => return Err(usage(format!("`{other}` is not a query"))),
    };
    let base: ObjectId = raw.base.parse().map_err(|_| {
        usage("base is the target branch's tip as a full commit id, never a ref name")
    })?;
    if raw.person.as_deref() == Some("") {
        return Err(usage("person is a forge login or null, never empty"));
    }
    for (key, value) in [
        ("git_dir", &raw.git_dir),
        ("work_tree", &raw.work_tree),
        ("root_id", &raw.root_id),
    ] {
        if value.as_deref() == Some("") {
            return Err(usage(format!("{key} is empty")));
        }
    }
    if raw.paths.is_empty() {
        return Err(usage("the query names no path"));
    }
    let mut seen = BTreeSet::new();
    let mut paths = Vec::with_capacity(raw.paths.len());
    for entry in raw.paths {
        if entry.path.is_empty() {
            return Err(usage("a path is empty"));
        }
        if !seen.insert(entry.path.clone()) {
            return Err(usage(format!("`{}` is asked twice", entry.path)));
        }
        let content = match entry.content {
            None => None,
            Some(text) => Some(decode_base64(&text).ok_or_else(|| {
                usage(format!(
                    "the content of `{}` is not standard base64",
                    entry.path
                ))
            })?),
        };
        if query == QueryKind::Judge && content.is_none() {
            return Err(usage(format!(
                "a judge query carries content for every path; `{}` has none",
                entry.path
            )));
        }
        paths.push(QueryPath {
            path: entry.path,
            content,
        });
    }
    Ok(Query {
        query,
        base,
        person: raw.person,
        paths,
        pins: Pins {
            git_dir: raw.git_dir,
            work_tree: raw.work_tree,
            root_id: raw.root_id,
        },
    })
}

/// Standard base64 with padding (RFC 4648 §4), refusing unused bits that are not zero.
pub fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if bytes.len() % 4 != 0 {
        return None;
    }
    let value = |c: u8| -> Option<u32> {
        match c {
            b'A'..=b'Z' => Some(u32::from(c - b'A')),
            b'a'..=b'z' => Some(u32::from(c - b'a') + 26),
            b'0'..=b'9' => Some(u32::from(c - b'0') + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    };
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    let chunks = bytes.chunks(4);
    let last = chunks.len().saturating_sub(1);
    for (i, chunk) in chunks.enumerate() {
        let pad = chunk.iter().rev().take_while(|&&c| c == b'=').count();
        if pad > 2 || (pad > 0 && i != last) {
            return None;
        }
        let mut n = 0u32;
        for &c in &chunk[..4 - pad] {
            n = (n << 6) | value(c)?;
        }
        n <<= 6 * pad as u32;
        let [_, a, b, c] = n.to_be_bytes();
        let decoded = [a, b, c];
        let keep = 3 - pad;
        if decoded[keep..].iter().any(|&x| x != 0) {
            return None;
        }
        out.extend_from_slice(&decoded[..keep]);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::ErrorKind;

    const BASE: &str = "5d41402abc4b2a76b9719d911017c592a3f0b2c1";

    fn doc(rest: &str) -> String {
        format!(r#"{{"schema":1,"query":"policy","base":"{BASE}","person":null,{rest}}}"#)
    }

    fn refused(text: &str) -> String {
        let e = parse(text).expect_err(text);
        assert_eq!(e.kinds, vec![ErrorKind::Usage], "{text}");
        e.message
    }

    #[test]
    fn a_policy_query_reads_its_paths_person_and_garitas_own_pins() {
        let q = parse(&doc(
            r#""paths":[{"path":"a"},{"path":"b/c"}],"git_dir":"/r/.git","work_tree":"/r","root_id":"1:2""#,
        ))
        .unwrap();
        assert_eq!(q.query, QueryKind::Policy);
        assert_eq!(q.base.as_str(), BASE);
        assert_eq!(q.person, None);
        assert_eq!(
            q.paths.iter().map(|p| p.path.as_str()).collect::<Vec<_>>(),
            ["a", "b/c"]
        );
        assert_eq!(q.pins.root_id.as_deref(), Some("1:2"));
        let q = parse(&doc(r#""paths":[{"path":"a"}]"#).replace("null", "\"alice\"")).unwrap();
        assert_eq!(q.person.as_deref(), Some("alice"));
    }

    #[test]
    fn a_judge_query_decodes_each_paths_content() {
        let text = doc(r#""paths":[{"path":"a","content":"LS0tClN0YXR1czogQWNjZXB0ZWQK"}]"#)
            .replace("\"policy\"", "\"judge\"");
        let q = parse(&text).unwrap();
        assert_eq!(q.query, QueryKind::Judge);
        assert_eq!(
            q.paths[0].content.as_deref(),
            Some(&b"---\nStatus: Accepted\n"[..])
        );
        let missing = doc(r#""paths":[{"path":"a"}]"#).replace("\"policy\"", "\"judge\"");
        refused(&missing);
    }

    #[test]
    fn strict_in_every_malformed_document_is_a_usage_error() {
        let ok_paths = r#""paths":[{"path":"a"}]"#;
        for text in [
            String::new(),
            "[]".into(),
            "{".into(),
            doc(r#""paths":[{"path":"a"},{"path":"a"}]"#),
            doc(r#""paths":[{"path":"a","extra":1}]"#),
            doc(&format!(r#"{ok_paths},"extra":1"#)),
            doc(&format!(r#"{ok_paths},"git_dir":null"#)),
            doc(&format!(r#"{ok_paths},"root_id":"""#)),
            doc(r#""paths":[]"#),
            doc(r#""paths":[{"path":""}]"#),
            doc(r#""paths":[{"path":"a","content":null}]"#),
            doc(r#""paths":[{"path":"a","content":"not base64"}]"#),
            doc(ok_paths).replace("\"policy\"", "\"other\""),
            doc(ok_paths).replace("\"schema\":1", "\"schema\":2"),
            doc(ok_paths).replace(BASE, "main"),
            doc(ok_paths).replace(BASE, &BASE[..12]),
            doc(ok_paths).replace("\"person\":null,", ""),
            doc(ok_paths).replace("null", "\"\""),
            doc(ok_paths).replace("\"person\":null,", "\"person\":null,\"person\":\"a\","),
        ] {
            refused(&text);
        }
    }

    #[test]
    fn base64_is_standard_padded_and_canonical() {
        assert_eq!(decode_base64("").unwrap(), b"");
        assert_eq!(decode_base64("YQ==").unwrap(), b"a");
        assert_eq!(decode_base64("YWI=").unwrap(), b"ab");
        assert_eq!(decode_base64("YWJj").unwrap(), b"abc");
        assert_eq!(decode_base64("+/8=").unwrap(), [0xfb, 0xff]);
        for bad in [
            "YQ", "YQ=", "Y===", "YR==", "YQ==YQ==", "-_8=", "YW J", "=YWI",
        ] {
            assert_eq!(decode_base64(bad), None, "{bad}");
        }
    }
}
