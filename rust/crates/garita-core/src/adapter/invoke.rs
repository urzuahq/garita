//! The flags an adapter's parser needs on the command line (RFC-2 §2).

use super::Adapter;

/// Inserts `flags` before a literal `--`, which ends a tool's options, else at the end.
fn insert(argv: &mut Vec<String>, flags: &[&str]) {
    let at = argv
        .iter()
        .skip(1)
        .position(|a| a == "--")
        .map_or(argv.len(), |i| i + 1);
    for (offset, flag) in flags.iter().enumerate() {
        argv.insert(at + offset, (*flag).to_string());
    }
}

/// Every value of an option given as `--name=value` or `--name value` among `args`, up to any `--`.
fn option_values<'a>(args: &'a [String], name: &str) -> Vec<&'a str> {
    let prefix = format!("{name}=");
    let mut values = Vec::new();
    let mut args = args.iter().take_while(|a| *a != "--");
    while let Some(arg) = args.next() {
        if let Some(value) = arg.strip_prefix(&prefix) {
            values.push(value);
        } else if arg == name {
            values.push(args.next().map_or("", String::as_str));
        }
    }
    values
}

fn option_value<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    option_values(args, name).into_iter().next()
}

/// oxlint's output format, given as `--format` or `-f`.
fn format_of(args: &[String]) -> Option<&str> {
    option_value(args, "--format").or_else(|| option_value(args, "-f"))
}

fn has_flag(argv: &[String], name: &str) -> bool {
    option_value(argv.get(1..).unwrap_or_default(), name).is_some()
}

/// Whether the `--message-format` values, which cargo combines, print diagnostics as JSON.
/// `json-render-diagnostics` does not: cargo renders them as text on stderr instead.
fn cargo_json(formats: &[&str]) -> bool {
    let items: Vec<&str> = formats
        .iter()
        .flat_map(|f| f.split(','))
        .map(str::trim)
        .collect();
    items.iter().all(|i| i.starts_with("json")) && !items.contains(&"json-render-diagnostics")
}

impl Adapter {
    /// Appends what this adapter's parser needs when the command does not carry it already.
    /// Through turbo nothing is added: each task runs its package's own script, which may not
    /// be this tool at all, so the parser reads whatever that script prints.
    pub fn complete_argv(self, argv: &mut Vec<String>, via_turbo: bool) -> Result<(), String> {
        if via_turbo {
            let outer = argv.get(1..).unwrap_or_default();
            if self == Adapter::Oxlint && format_of(outer).is_some() {
                return Err(
                    "with `via: turbo`, `--format` before `--` goes to turbo, which rejects it; put it after `--` so it reaches oxlint"
                        .to_string(),
                );
            }
            return Ok(());
        }
        match self {
            Adapter::Oxlint => match format_of(argv.get(1..).unwrap_or_default()) {
                None => insert(argv, &["--format=json"]),
                Some("json") => {}
                Some(other) => {
                    return Err(format!(
                        "the oxlint parser reads `--format=json`, but the command passes `--format {other}`"
                    ));
                }
            },
            Adapter::Tsc if !has_flag(argv, "--pretty") => {
                insert(argv, &["--pretty", "false"]);
            }
            Adapter::Cargo => {
                let formats = option_values(argv.get(1..).unwrap_or_default(), "--message-format");
                if formats.is_empty() {
                    insert(argv, &["--message-format=json"]);
                } else if !cargo_json(&formats) {
                    return Err(format!(
                        "the cargo parser reads `--message-format=json`, but the command passes `--message-format {}`",
                        formats.join(" --message-format ")
                    ));
                }
            }
            Adapter::Vitest => vitest_argv(argv)?,
            Adapter::Tsc | Adapter::Oxfmt | Adapter::ExitCode => {}
        }
        Ok(())
    }

    /// Where a parser that reads its report from a file finds it: the file the command names,
    /// else `own`, which is added to the command. `None` for a parser that reads stdout.
    pub fn report_path(self, argv: &mut Vec<String>, own: &str) -> Option<String> {
        match self {
            Adapter::Vitest => {
                if let Some(named) = vitest_output_file(argv.get(1..).unwrap_or_default()) {
                    return Some(named.to_string());
                }
                insert(argv, &[&format!("{VITEST_OUTPUT}={own}")]);
                Some(own.to_string())
            }
            _ => None,
        }
    }
}

const VITEST_OUTPUT: &str = "--outputFile.json";

/// The json reporter's file, given as `--outputFile.json` or, for every reporter, `--outputFile`.
fn vitest_output_file(args: &[String]) -> Option<&str> {
    let last = |name| option_values(args, name).pop();
    last(VITEST_OUTPUT).or_else(|| last("--outputFile"))
}

fn vitest_argv(argv: &mut Vec<String>) -> Result<(), String> {
    let args = argv.get(1..).unwrap_or_default();
    let reporters = option_values(args, "--reporter");
    if reporters.iter().any(|r| r.is_empty()) {
        return Err("the command passes `--reporter` without a value".to_string());
    }
    for name in [VITEST_OUTPUT, "--outputFile"] {
        if option_values(args, name).iter().any(|p| p.is_empty()) {
            return Err(format!("the command passes `{name}` without a path"));
        }
    }
    if let Some(named) = vitest_output_file(args).filter(|p| std::path::Path::new(p).is_relative())
    {
        let root = ["--root", "-r", "--dir"]
            .into_iter()
            .find(|flag| option_value(args, flag).is_some());
        if let Some(root) = root {
            return Err(format!(
                "the command names the relative report path `{named}` with `{root}`, and Vitest resolves it against its root, not the check's directory; give an absolute path or drop `{root}`"
            ));
        }
    }
    if reporters.is_empty() {
        insert(argv, &["--reporter=json"]);
    } else if !reporters.contains(&"json") {
        return Err(format!(
            "the vitest parser reads `--reporter=json`, but the command passes `--reporter {}`",
            reporters.join(" --reporter ")
        ));
    }
    Ok(())
}

/// Appends `--summarize` and `--continue` to a turbo command when absent (RFC-2 §5).
pub fn complete_turbo_argv(argv: &mut Vec<String>) {
    for flag in ["--summarize", "--continue"] {
        let present = argv
            .iter()
            .skip(1)
            .take_while(|a| *a != "--")
            .any(|a| a == flag || a.starts_with(&format!("{flag}=")));
        if !present {
            insert(argv, &[flag]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_string()).collect()
    }

    fn completed(adapter: Adapter, words: &[&str], via_turbo: bool) -> Result<Vec<String>, String> {
        let mut a = argv(words);
        adapter.complete_argv(&mut a, via_turbo).map(|()| a)
    }

    #[test]
    fn oxlint_gets_json_unless_it_has_it() {
        assert_eq!(
            completed(Adapter::Oxlint, &["oxlint", "a.ts"], false),
            Ok(argv(&["oxlint", "a.ts", "--format=json"]))
        );
        assert_eq!(
            completed(
                Adapter::Oxlint,
                &["oxlint", "--format", "json", "a.ts"],
                false
            ),
            Ok(argv(&["oxlint", "--format", "json", "a.ts"]))
        );
        assert_eq!(
            completed(Adapter::Oxlint, &["oxlint", "--format=json"], false),
            Ok(argv(&["oxlint", "--format=json"]))
        );
        assert_eq!(
            completed(Adapter::Oxlint, &["oxlint", "--", "-a.ts"], false),
            Ok(argv(&["oxlint", "--format=json", "--", "-a.ts"]))
        );
    }

    #[test]
    fn oxlint_format_given_as_dash_f_is_read_too() {
        for words in [
            &["oxlint", "-f", "stylish", "."][..],
            &["oxlint", "-f=unix", "."],
        ] {
            let err = completed(Adapter::Oxlint, words, false).unwrap_err();
            assert!(err.contains("--format"), "{err}");
        }
        assert_eq!(
            completed(Adapter::Oxlint, &["oxlint", "-f", "json", "."], false),
            Ok(argv(&["oxlint", "-f", "json", "."]))
        );
        assert!(completed(Adapter::Oxlint, &["turbo", "lint", "-f", "json"], true).is_err());
    }

    #[test]
    fn oxlint_with_another_format_is_an_error() {
        let err = completed(Adapter::Oxlint, &["oxlint", "--format=stylish"], false).unwrap_err();
        assert!(err.contains("--format stylish"), "{err}");
    }

    #[test]
    fn tsc_gets_plain_output_except_behind_turbo() {
        assert_eq!(
            completed(Adapter::Tsc, &["tsc", "--noEmit"], false),
            Ok(argv(&["tsc", "--noEmit", "--pretty", "false"]))
        );
        assert_eq!(
            completed(Adapter::Tsc, &["tsc", "--pretty", "false"], false),
            Ok(argv(&["tsc", "--pretty", "false"]))
        );
        assert_eq!(
            completed(Adapter::Tsc, &["turbo", "type-check"], true),
            Ok(argv(&["turbo", "type-check"]))
        );
    }

    #[test]
    fn cargo_gets_json_messages_before_the_tools_own_arguments() {
        assert_eq!(
            completed(
                Adapter::Cargo,
                &["cargo", "clippy", "--workspace", "--", "-D", "warnings"],
                false
            ),
            Ok(argv(&[
                "cargo",
                "clippy",
                "--workspace",
                "--message-format=json",
                "--",
                "-D",
                "warnings"
            ]))
        );
        for words in [
            &["cargo", "check", "--message-format=json"][..],
            &["cargo", "test", "--message-format", "json-diagnostic-short"],
            &[
                "cargo",
                "build",
                "--message-format=json,json-diagnostic-rendered-ansi",
            ],
        ] {
            assert_eq!(completed(Adapter::Cargo, words, false), Ok(argv(words)));
        }
        for format in ["short", "human", "json,json-render-diagnostics"] {
            let words = ["cargo", "check", "--message-format", format];
            let err = completed(Adapter::Cargo, &words, false).unwrap_err();
            assert!(err.contains(format), "{err}");
        }
        for words in [
            &[
                "cargo",
                "check",
                "--message-format",
                "json",
                "--message-format",
                "json-render-diagnostics",
            ][..],
            &[
                "cargo",
                "check",
                "--message-format=json",
                "--message-format=short",
            ],
            &[
                "cargo",
                "check",
                "--message-format",
                "json",
                "--message-format=json,json-render-diagnostics",
            ],
        ] {
            let err = completed(Adapter::Cargo, words, false).unwrap_err();
            assert!(err.contains("--message-format"), "{err}");
        }
        assert_eq!(
            completed(
                Adapter::Cargo,
                &[
                    "cargo",
                    "check",
                    "--message-format=json",
                    "--message-format=json-diagnostic-short"
                ],
                false
            ),
            Ok(argv(&[
                "cargo",
                "check",
                "--message-format=json",
                "--message-format=json-diagnostic-short"
            ]))
        );
        assert_eq!(
            completed(
                Adapter::Cargo,
                &["cargo", "test", "--", "--message-format", "short"],
                false
            ),
            Ok(argv(&[
                "cargo",
                "test",
                "--message-format=json",
                "--",
                "--message-format",
                "short"
            ]))
        );
        assert_eq!(
            completed(Adapter::Cargo, &["turbo", "run", "clippy"], true),
            Ok(argv(&["turbo", "run", "clippy"]))
        );
    }

    #[test]
    fn vitest_gets_the_json_reporter_unless_it_has_it() {
        assert_eq!(
            completed(Adapter::Vitest, &["vitest", "run"], false),
            Ok(argv(&["vitest", "run", "--reporter=json"]))
        );
        for words in [
            &["vitest", "run", "--reporter=json"][..],
            &["vitest", "run", "--reporter", "json"],
            &["vitest", "run", "--reporter=default", "--reporter", "json"],
        ] {
            assert_eq!(completed(Adapter::Vitest, words, false), Ok(argv(words)));
        }
        let err =
            completed(Adapter::Vitest, &["vitest", "run", "--reporter=dot"], false).unwrap_err();
        assert!(err.contains("--reporter dot"), "{err}");
        assert_eq!(
            completed(Adapter::Vitest, &["turbo", "test"], true),
            Ok(argv(&["turbo", "test"]))
        );
    }

    #[test]
    fn vitest_reporter_after_the_separator_is_not_vitests() {
        assert_eq!(
            completed(
                Adapter::Vitest,
                &["vitest", "run", "--", "--reporter=dot"],
                false
            ),
            Ok(argv(&[
                "vitest",
                "run",
                "--reporter=json",
                "--",
                "--reporter=dot"
            ]))
        );
    }

    #[test]
    fn vitest_options_without_a_value_are_refused() {
        for (words, said) in [
            (&["vitest", "run", "--reporter"][..], "`--reporter`"),
            (&["vitest", "run", "--reporter="], "`--reporter`"),
            (
                &["vitest", "run", "--outputFile.json="],
                "`--outputFile.json`",
            ),
            (
                &["vitest", "run", "--outputFile", "--", "a"],
                "`--outputFile`",
            ),
        ] {
            let err = completed(Adapter::Vitest, words, false).unwrap_err();
            assert!(err.contains(said), "{words:?}: {err}");
        }
    }

    #[test]
    fn vitest_relative_report_path_with_another_root_is_refused() {
        for words in [
            &["vitest", "run", "--root", "pkg", "--outputFile=r.json"][..],
            &["vitest", "run", "-r=pkg", "--outputFile.json", "out/r.json"],
            &["vitest", "run", "--outputFile=./r.json", "--dir", "src"],
        ] {
            let err = completed(Adapter::Vitest, words, false).unwrap_err();
            assert!(err.contains("relative report path"), "{words:?}: {err}");
        }
        for words in [
            &["vitest", "run", "--root=pkg", "--outputFile=/tmp/r.json"][..],
            &["vitest", "run", "--root=pkg"],
            &[
                "vitest",
                "run",
                "--outputFile=r.json",
                "--",
                "--root",
                "pkg",
            ],
            &[
                "vitest",
                "run",
                "-r",
                "pkg",
                "--outputFile=all.json",
                "--outputFile.json=/tmp/j.json",
            ],
        ] {
            assert!(
                completed(Adapter::Vitest, words, false).is_ok(),
                "{words:?}"
            );
        }
    }

    #[test]
    fn vitest_report_path_is_the_commands_own_else_garitas() {
        let mut a = argv(&["vitest", "run", "--reporter=json", "--", "x"]);
        assert_eq!(
            Adapter::Vitest.report_path(&mut a, "/tmp/g/0.json"),
            Some("/tmp/g/0.json".to_string())
        );
        assert_eq!(
            a,
            argv(&[
                "vitest",
                "run",
                "--reporter=json",
                "--outputFile.json=/tmp/g/0.json",
                "--",
                "x"
            ])
        );
        for (words, named) in [
            (&["vitest", "run", "--outputFile=r.json"][..], "r.json"),
            (&["vitest", "run", "--outputFile.json", "j.json"], "j.json"),
            (
                &[
                    "vitest",
                    "run",
                    "--outputFile=all.json",
                    "--outputFile.json=j.json",
                ],
                "j.json",
            ),
        ] {
            let mut a = argv(words);
            assert_eq!(
                Adapter::Vitest.report_path(&mut a, "/tmp/own"),
                Some(named.to_string())
            );
            assert_eq!(a, argv(words), "the command's own path is left as it is");
        }
        let mut a = argv(&["vitest", "run", "--", "--outputFile=x.json"]);
        assert_eq!(
            Adapter::Vitest.report_path(&mut a, "/tmp/own"),
            Some("/tmp/own".to_string())
        );
        let mut a = argv(&["cargo", "test"]);
        assert_eq!(Adapter::Cargo.report_path(&mut a, "/tmp/own"), None);
        assert_eq!(a, argv(&["cargo", "test"]));
    }

    #[test]
    fn oxfmt_and_exit_code_are_left_alone() {
        for adapter in [Adapter::Oxfmt, Adapter::ExitCode] {
            assert_eq!(
                completed(adapter, &["t", "x"], false),
                Ok(argv(&["t", "x"]))
            );
        }
    }

    #[test]
    fn via_turbo_the_command_gets_only_turbos_own_flags() {
        let turbo = |adapter: Adapter, words: &[&str]| {
            let mut a = argv(words);
            adapter.complete_argv(&mut a, true)?;
            complete_turbo_argv(&mut a);
            Ok::<_, String>(a)
        };
        assert_eq!(
            turbo(
                Adapter::Oxlint,
                &["pnpm", "turbo", "lint:check", "--output-logs=errors-only"]
            ),
            Ok(argv(&[
                "pnpm",
                "turbo",
                "lint:check",
                "--output-logs=errors-only",
                "--summarize",
                "--continue",
            ]))
        );
        assert_eq!(
            turbo(
                Adapter::Oxlint,
                &["turbo", "lint:check", "--", "--quiet", "--", "extra"]
            ),
            Ok(argv(&[
                "turbo",
                "lint:check",
                "--summarize",
                "--continue",
                "--",
                "--quiet",
                "--",
                "extra",
            ]))
        );
        assert_eq!(
            turbo(
                Adapter::Oxlint,
                &["turbo", "lint", "--", "--format=stylish"]
            ),
            Ok(argv(&[
                "turbo",
                "lint",
                "--summarize",
                "--continue",
                "--",
                "--format=stylish"
            ]))
        );
        let err = turbo(Adapter::Oxlint, &["turbo", "lint:check", "--format=json"]).unwrap_err();
        assert!(err.contains("after `--`"), "{err}");
    }

    #[test]
    fn turbo_gets_summarize_and_continue_once() {
        let mut a = argv(&["turbo", "run", "t", "--continue", "--", "x"]);
        complete_turbo_argv(&mut a);
        assert_eq!(
            a,
            argv(&["turbo", "run", "t", "--continue", "--summarize", "--", "x"])
        );
        complete_turbo_argv(&mut a);
        assert_eq!(a.iter().filter(|w| *w == "--summarize").count(), 1);
    }
}
