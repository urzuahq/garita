//! Reads the GitHub API through the `gh` CLI, which holds the user's or the job's token, so
//! garita stores no credential and needs no HTTP client of its own.

use std::path::{Path, PathBuf};
use std::time::Duration;

use garita_core::forge::{Forge, Reply};

use crate::process::{self, Invocation, Outcome};

const TIMEOUT: Duration = Duration::from_secs(30);
const MEMORY_LIMIT: usize = 8 * 1024 * 1024;

#[cfg(unix)]
const DISCARD: &str = "/dev/null";
#[cfg(not(unix))]
const DISCARD: &str = "NUL";

/// `gh api` against one host.
pub struct Gh {
    pub program: PathBuf,
    pub cwd: PathBuf,
    /// `None` for github.com.
    pub hostname: Option<String>,
}

impl Gh {
    fn call(&self, path: &str, accept: &str) -> Reply {
        self.send("GET", path, accept, &[])
    }

    fn send(&self, method: &str, path: &str, accept: &str, fields: &[(&str, &str)]) -> Reply {
        let mut argv = vec![
            self.program.to_string_lossy().into_owned(),
            "api".to_string(),
            "--include".to_string(),
            "--method".to_string(),
            method.to_string(),
            "-H".to_string(),
            format!("Accept: {accept}"),
            "-H".to_string(),
            "X-GitHub-Api-Version: 2022-11-28".to_string(),
        ];
        if let Some(host) = &self.hostname {
            argv.extend(["--hostname".to_string(), host.clone()]);
        }
        argv.push(path.trim_start_matches('/').to_string());
        for (key, value) in fields {
            argv.extend(["--raw-field".to_string(), format!("{key}={value}")]);
        }
        let mut inv = Invocation::new(argv, &self.cwd, TIMEOUT, Path::new(DISCARD));
        inv.memory_limit = MEMORY_LIMIT;
        inv.env = vec![("GH_PROMPT_DISABLED".into(), "1".into())];
        match process::run(&inv) {
            Ok(Outcome::Ran(done)) if done.timed_out => {
                Reply::Failed(format!("`gh api` ran past {}s", TIMEOUT.as_secs()))
            }
            Ok(Outcome::Ran(done)) if done.stdout_truncated => {
                Reply::Failed("the answer is too large to read".to_string())
            }
            Ok(Outcome::Ran(done)) => parse(&done.stdout).unwrap_or_else(|| {
                let why = done.stderr.lines().next().unwrap_or("no answer").trim();
                Reply::Failed(format!("`gh api` gave no HTTP answer: {why}"))
            }),
            Ok(Outcome::CouldNotStart { reason }) => Reply::Failed(reason),
            Err(e) => Reply::Failed(e.to_string()),
        }
    }
}

impl Forge for Gh {
    fn get(&self, path: &str) -> Reply {
        self.call(path, "application/vnd.github+json")
    }

    fn get_raw(&self, path: &str) -> Reply {
        self.call(path, "application/vnd.github.raw")
    }

    fn post(&self, path: &str, fields: &[(&str, &str)]) -> Reply {
        self.send("POST", path, "application/vnd.github+json", fields)
    }
}

/// The status and body of `gh api --include` output: a status line, headers, a blank line.
fn parse(out: &str) -> Option<Reply> {
    let rest = out.strip_prefix("HTTP/")?;
    let status = rest.split_whitespace().nth(1)?.parse().ok()?;
    let body = out
        .split_once("\r\n\r\n")
        .or_else(|| out.split_once("\n\n"))
        .map_or("", |(_, body)| body);
    Some(Reply::Answered {
        status,
        body: body.to_string(),
    })
}

/// The owner, repository and host a GitHub remote URL names; `None` for any other URL.
pub fn github_remote(url: &str) -> Option<(String, String, Option<String>)> {
    let url = url.trim();
    let (host, path) = if let Some(rest) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .or_else(|| url.strip_prefix("ssh://"))
    {
        let (authority, path) = rest.split_once('/')?;
        let host = authority.rsplit('@').next()?;
        (host.split(':').next()?, path)
    } else {
        let (user_host, path) = url.split_once(':')?;
        (user_host.rsplit('@').next()?, path)
    };
    if !host.contains("github") {
        return None;
    }
    let path = path.trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let (owner, repo) = path.split_once('/')?;
    if owner.is_empty() || repo.is_empty() || repo.contains('/') {
        return None;
    }
    let hostname = (host != "github.com").then(|| host.to_string());
    Some((owner.to_string(), repo.to_string(), hostname))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gh_include_output_gives_the_status_and_body() {
        let out = "HTTP/2.0 404 Not Found\r\nContent-Type: application/json\r\n\r\n{\"message\":\"Not Found\"}";
        assert_eq!(
            parse(out),
            Some(Reply::Answered {
                status: 404,
                body: "{\"message\":\"Not Found\"}".into()
            })
        );
        assert_eq!(
            parse("HTTP/1.1 200 OK\nA: b\n\n[]"),
            Some(Reply::Answered {
                status: 200,
                body: "[]".into()
            })
        );
        assert_eq!(parse("gh: not logged in"), None);
    }

    #[test]
    fn github_remotes_in_each_url_form() {
        let acme = Some(("acme".into(), "widgets".into(), None));
        assert_eq!(github_remote("https://github.com/acme/widgets.git"), acme);
        assert_eq!(github_remote("git@github.com:acme/widgets.git"), acme);
        assert_eq!(github_remote("ssh://git@github.com/acme/widgets"), acme);
        assert_eq!(
            github_remote("https://github.example.com/acme/widgets"),
            Some((
                "acme".into(),
                "widgets".into(),
                Some("github.example.com".into())
            ))
        );
        assert_eq!(
            github_remote("https://gitlab.example.com/acme/widgets"),
            None
        );
        assert_eq!(github_remote("/srv/git/widgets.git"), None);
    }
}
