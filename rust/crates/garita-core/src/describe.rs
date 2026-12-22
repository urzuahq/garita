//! What `garita describe` prints: the commands, their inputs and how a reader may call them.

use serde::Serialize;

use crate::report::Trigger;

/// The `<major>.<minor>` of the agent CLI contract the output follows.
pub const CONTRACT_VERSION: &str = "1.3";

/// The configuration file garita reads, relative to the repository root.
pub const CONFIG_PATH: &str = ".garita/config.yaml";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Describe {
    pub name: &'static str,
    pub version: String,
    pub contract_version: &'static str,
    pub system: u8,
    pub args: Vec<Arg>,
    pub env: Vec<Env>,
    pub config: Vec<ConfigFile>,
    /// garita has no log, so this is always null.
    pub log: Option<Log>,
    pub commands: Vec<Command>,
}

impl Describe {
    /// One line of compact JSON; plain strings and numbers always serialize.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn command(&self, name: &str) -> Option<&Command> {
        self.commands.iter().find(|c| c.name == name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Command {
    pub name: &'static str,
    pub profile: &'static str,
    pub safe: bool,
    pub scopes: Vec<&'static str>,
    pub metrics: Vec<&'static str>,
    pub args: Vec<Arg>,
    /// Null unless the command reads a document on standard input.
    pub stdin: Option<Stdin>,
    /// The agent-cli-kit RFC-7 queries the command answers, under the name RFC-7 §9 reserves.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub queries: Vec<&'static str>,
    /// The finding ids garita raises itself from the command: its extended contract (RFC-1 §5).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<&'static str>,
}

/// The ids `garita doctor` raises about the local setup; [`crate::forge::RULES`] adds the
/// forge's.
pub const DOCTOR_LOCAL_RULES: [&str; 19] = [
    "doctor/hook-missing",
    "doctor/hook-outdated",
    "doctor/hook-modified",
    "doctor/hook-calls-garita",
    "doctor/hook-foreign",
    "doctor/hook-not-executable",
    "doctor/garita-not-on-path",
    "doctor/cwd-missing",
    "doctor/partition-root-missing",
    "doctor/unknown-parser",
    "doctor/tool-not-executable",
    "doctor/tool-missing",
    "doctor/contract-version",
    "doctor/native-describe",
    "doctor/receipts-not-ignored",
    "doctor/shallow",
    "doctor/trigger-without-checks",
    "doctor/base-unresolved",
    "doctor/builtin-released",
];

fn doctor_rules() -> Vec<&'static str> {
    DOCTOR_LOCAL_RULES
        .into_iter()
        .chain(crate::forge::RULES)
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ArgKind {
    Flag,
    Option,
    Positional,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ArgType {
    String,
    Integer,
    Path,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Arg {
    pub name: &'static str,
    pub kind: ArgKind,
    /// Set for an option or a positional, never for a flag.
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub value_type: Option<ArgType>,
    pub required: bool,
    pub repeatable: bool,
    pub means: &'static str,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<&'static str>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub after_separator: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Env {
    pub name: &'static str,
    pub means: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConfigFile {
    pub path: &'static str,
    pub format: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Log {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arg: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub env: Option<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Stdin {
    pub format: &'static str,
    pub means: &'static str,
}

fn flag(name: &'static str, means: &'static str) -> Arg {
    Arg {
        name,
        kind: ArgKind::Flag,
        value_type: None,
        required: false,
        repeatable: false,
        means,
        values: Vec::new(),
        after_separator: false,
    }
}

fn valued(kind: ArgKind, name: &'static str, value_type: ArgType, means: &'static str) -> Arg {
    Arg {
        name,
        kind,
        value_type: Some(value_type),
        required: false,
        repeatable: false,
        means,
        values: Vec::new(),
        after_separator: false,
    }
}

fn run_args() -> Vec<Arg> {
    let trigger = Arg {
        values: Trigger::ALL.iter().map(|t| t.as_str()).collect(),
        ..valued(
            ArgKind::Option,
            "--trigger",
            ArgType::String,
            "Where the run happens, which picks its scope and checks; commit when left out.",
        )
    };
    let files = Arg {
        repeatable: true,
        ..valued(
            ArgKind::Option,
            "--files",
            ArgType::Path,
            "Repository-relative files that replace the trigger's scope; it takes several values.",
        )
    };
    let checks = Arg {
        repeatable: true,
        ..valued(
            ArgKind::Positional,
            "checks",
            ArgType::String,
            "Names of checks in the config to run, in place of the trigger's checks.",
        )
    };
    let after = Arg {
        repeatable: true,
        after_separator: true,
        ..valued(
            ArgKind::Positional,
            "files",
            ArgType::Path,
            "More files for --files, such as ones that begin with a dash.",
        )
    };
    let actors = valued(
        ArgKind::Option,
        "--actors",
        ArgType::Path,
        "A file outside the work tree, written by the CI host, given as --actors=<absolute path> to each native check whose gate command takes --actors, on a run with --base; without --base it is ignored unchecked. garita checks only that it is a regular file outside the work tree and never reads it. It is only as trustworthy as the run, since a change can add checks that rewrite it: write it where the run's checks cannot, or judge the decider verdict in a job the change cannot influence.",
    );
    vec![trigger, base(), actors, files, checks, after]
}

fn policy_args() -> Vec<Arg> {
    let option = |name, value_type, means| valued(ArgKind::Option, name, value_type, means);
    vec![
        option(
            "--work-tree",
            ArgType::Path,
            "The top of the work tree that holds the paths; git finds its git dir. Given once, here or as the stdin document's work_tree; without either, the work tree holding the current directory.",
        ),
        option(
            "--base",
            ArgType::String,
            "The fetched target ref, named as its remote-tracking branch without the refs/remotes/ prefix (such as origin/main), or its full commit id; HEAD, a local branch, a full ref name and other revisions are a usage error. The policy is read from .garita/config.yaml there alone. With --path, in place of the stdin document, whose base is a commit.",
        ),
        flag(
            "--offline",
            "The fetch of the target ref failed, so --base is the ref as last fetched; the answer carries an info finding, policy-stale.",
        ),
        Arg {
            repeatable: true,
            ..option(
                "--path",
                ArgType::Path,
                "A repository-relative path to judge, once per path. With --base, in place of the stdin document.",
            )
        },
    ]
}

fn policy_stdin() -> Stdin {
    Stdin {
        format: "json",
        means: "The agent-cli-kit RFC-7 query document, read when neither --base nor --path is given. garita answers query policy; judge is not-run. It also takes its own key work_tree, given once, there or as --work-tree.",
    }
}

fn judge_args() -> Vec<Arg> {
    let option = |name, value_type, means| valued(ArgKind::Option, name, value_type, means);
    let mut args = policy_args();
    if let Some(path) = args.iter_mut().find(|a| a.name == "--path") {
        path.means = "A repository-relative path to judge, each followed by its --content. With --base, in place of the stdin document.";
    }
    args.push(Arg {
        repeatable: true,
        ..option(
            "--content",
            ArgType::Path,
            "The file holding the full content the write would leave at the --path before it, or `-` for stdin, which one path at most may use. Over 1 MiB for a path, or 10 MiB in all, refuses every path.",
        )
    });
    args
}

fn judge_stdin() -> Stdin {
    Stdin {
        format: "json",
        means: "The agent-cli-kit RFC-7 query document, read when neither --base nor --path is given. garita answers query judge; policy is not-run. Each path carries its content as base64. It also takes its own key work_tree, given once, there or as --work-tree.",
    }
}

fn base() -> Arg {
    valued(
        ArgKind::Option,
        "--base",
        ArgType::String,
        "The git ref a change is measured against.",
    )
}

fn doctor_base() -> Arg {
    valued(
        ArgKind::Option,
        "--base",
        ArgType::String,
        "The target branch's ref, such as origin/main; the forge's rules for that branch are checked against the policy at its tip.",
    )
}

fn needs_person_args() -> Vec<Arg> {
    let option = |name, value_type, means| valued(ArgKind::Option, name, value_type, means);
    vec![
        Arg {
            required: true,
            ..option(
                "--pr",
                ArgType::Integer,
                "The pull request's number; its head commit is read from GitHub and judged, and the status is posted to it.",
            )
        },
        Arg {
            required: true,
            ..option(
                "--target",
                ArgType::String,
                "The target branch's remote-tracking ref, such as origin/main, from the poster's own configuration; the change is judged against its tip's policy whatever branch the pull request or the triggering payload names (RFC-11 §6).",
            )
        },
        flag(
            "--post",
            "Post the garita/needs-person status to the head commit through gh; without it the status is judged and reported, and nothing is posted.",
        ),
        flag(
            "--only-failure",
            "With --post, post the status only when it is failure: a success is judged and reported and nothing is posted, so a run that may not turn the status to passing, such as one started by a review, whose workflow file comes from the pull request's merge ref (RFC-11 §6), only re-judges toward failure.",
        ),
        option(
            "--needs",
            ArgType::Path,
            "A garita or agent-cli-kit report whose findings carry needs.group, the content-based needs the status covers. It is only as trustworthy as the step that wrote it: write it in the poster's own job with tools the target branch installs. A report that did not run, cannot be read or names a commit other than the head keeps the status failing, and so does leaving it out when the target tip's policy declares a native check.",
        ),
    ]
}

fn command(name: &'static str, safe: bool, scopes: &[&'static str], args: Vec<Arg>) -> Command {
    let metrics: &[&'static str] = if name == "run" {
        &["duration_ms", "files"]
    } else {
        &[]
    };
    Command {
        name,
        profile: "run",
        safe,
        scopes: scopes.to_vec(),
        metrics: metrics.to_vec(),
        args,
        stdin: None,
        queries: Vec::new(),
        rules: Vec::new(),
    }
}

/// `run` takes paths as `--files`, so it declares only the `base-ref` scope.
pub fn describe(version: &str) -> Describe {
    let replace = flag(
        "--replace",
        "Overwrite a hook that is not garita's, a symlinked one, or one in a hooks directory outside the repository.",
    );
    Describe {
        name: "garita",
        version: version.to_string(),
        contract_version: CONTRACT_VERSION,
        system: 0,
        args: Vec::new(),
        env: vec![Env {
            name: "HOSTNAME",
            means: "Names the machine in a receipt when the system's own host name cannot be read.",
        }],
        config: vec![ConfigFile {
            path: CONFIG_PATH,
            format: "yaml",
        }],
        log: None,
        commands: vec![
            command("run", false, &["base-ref"], run_args()),
            command("risk", true, &["base-ref"], vec![base()]),
            Command {
                stdin: Some(policy_stdin()),
                queries: vec!["policy"],
                ..command("policy", true, &[], policy_args())
            },
            Command {
                stdin: Some(judge_stdin()),
                queries: vec!["judge"],
                ..command("judge", true, &[], judge_args())
            },
            Command {
                rules: doctor_rules(),
                ..command("doctor", true, &[], vec![doctor_base()])
            },
            Command {
                rules: crate::forge::needs_person::RULES.to_vec(),
                ..command("needs-person", false, &[], needs_person_args())
            },
            command("hooks install", false, &[], vec![replace]),
            command("hooks uninstall", false, &[], Vec::new()),
        ],
    }
}
