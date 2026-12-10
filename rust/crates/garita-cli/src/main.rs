//! The `garita` command line.

use std::io::{IsTerminal, Write};
use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::error::ErrorKind;
use clap::{ArgMatches, Args, CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum};
use garita_core::report::{Report, RunContext, RunError, Trigger};
use garita_io::engine::{
    self, FlagInputs, JudgeRequest, POLICY_TIMEOUT, PolicyRequest, Request, SystemClock,
};
use garita_io::{doctor, hooks, needs_person};

#[derive(Parser)]
#[command(name = "garita", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the gate
    Run(RunArgs),
    /// Print the change's risk class, running no checks
    Risk {
        /// The ref a change is measured against
        #[arg(long)]
        base: Option<String>,
    },
    /// Answer, per path, whether a write needs a person, from the target branch's policy
    Policy(PolicyArgs),
    /// Give one verdict, allow or refuse, for the proposed content of each path
    Judge(JudgeArgs),
    /// Check the local setup, and that the forge enforces the reviews the policy asks for
    Doctor {
        /// The target branch, such as origin/main; its tip's policy is the one checked
        #[arg(long)]
        base: Option<String>,
    },
    /// Judge the garita/needs-person status of a pull request, and post it with --post
    NeedsPerson(NeedsPersonArgs),
    /// Print the commands this tool offers, as JSON
    Describe,
    /// Manage git hooks
    Hooks {
        #[command(subcommand)]
        action: HooksAction,
    },
}

#[derive(Args)]
struct RunArgs {
    /// Where the run happens; it picks the scope and the checks
    #[arg(long, value_enum, default_value_t = TriggerArg::Commit)]
    trigger: TriggerArg,
    /// The ref a change is measured against
    #[arg(long)]
    base: Option<String>,
    /// A file outside the work tree, written by the CI host, passed as `--actors=<absolute path>` to native checks that take it on a `--base` run, and ignored unchecked without `--base`; garita never reads it. It is only as trustworthy as the run, since a change can add checks that rewrite it: write it where the run's checks cannot, or judge the decider verdict in a job the change cannot influence
    #[arg(long)]
    actors: Option<PathBuf>,
    /// Repository-relative files that replace the trigger's scope; put files beginning with `-` after `--`
    #[arg(long, num_args = 0..)]
    files: Option<Vec<String>>,
    /// Run exactly these checks
    checks: Vec<String>,
    /// More files, after `--`
    #[arg(last = true)]
    rest: Vec<String>,
}

/// With neither `--base` nor `--path`, the query is the JSON document on stdin.
#[derive(Args)]
struct PolicyArgs {
    /// The top of the work tree that holds the paths; else the one holding the current directory
    #[arg(long)]
    work_tree: Option<PathBuf>,
    /// The fetched target ref, such as origin/main, or its commit
    #[arg(long)]
    base: Option<String>,
    /// The target ref could not be fetched, so --base is as last fetched
    #[arg(long)]
    offline: bool,
    /// A repository-relative path to judge; repeat it for several
    #[arg(long = "path")]
    paths: Vec<String>,
}

/// With neither `--base` nor `--path`, the query is the JSON document on stdin.
#[derive(Args)]
struct JudgeArgs {
    /// The top of the work tree that holds the paths; else the one holding the current directory
    #[arg(long)]
    work_tree: Option<PathBuf>,
    /// The fetched target ref, such as origin/main, or its commit
    #[arg(long)]
    base: Option<String>,
    /// The target ref could not be fetched, so --base is as last fetched
    #[arg(long)]
    offline: bool,
    /// A repository-relative path to judge; each is followed by its --content
    #[arg(long = "path")]
    paths: Vec<String>,
    /// The file holding the full content the write would leave, or `-` for stdin
    #[arg(long = "content")]
    contents: Vec<String>,
}

#[derive(Args)]
struct NeedsPersonArgs {
    /// The pull request's number
    #[arg(long)]
    pr: u64,
    /// The target branch's remote-tracking ref, such as origin/main, from the poster's own configuration
    #[arg(long)]
    target: String,
    /// Post the status to the head commit; without it nothing is posted
    #[arg(long)]
    post: bool,
    /// Post only a failure; a success is judged and reported, and not posted
    #[arg(long, requires = "post")]
    only_failure: bool,
    /// A report, written by the poster's own job, whose findings carry "needs group X"
    #[arg(long)]
    needs: Option<PathBuf>,
}

#[derive(Clone, Copy, ValueEnum)]
enum TriggerArg {
    Commit,
    Push,
    Ci,
    Merge,
}

impl From<TriggerArg> for Trigger {
    fn from(t: TriggerArg) -> Self {
        match t {
            TriggerArg::Commit => Trigger::Commit,
            TriggerArg::Push => Trigger::Push,
            TriggerArg::Ci => Trigger::Ci,
            TriggerArg::Merge => Trigger::Merge,
        }
    }
}

#[derive(Subcommand)]
enum HooksAction {
    /// Install the git hooks
    Install {
        /// Overwrite a hook that is not garita's, or a symlinked one
        #[arg(long)]
        replace: bool,
    },
    /// Remove the git hooks garita installed
    Uninstall,
}

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() -> ExitCode {
    std::panic::set_hook(Box::new(|_| {}));
    let matches = match Cli::command().try_get_matches() {
        Ok(matches) => matches,
        Err(e) => return usage_error(&e),
    };
    let cli = match Cli::from_arg_matches(&matches) {
        Ok(cli) => cli,
        Err(e) => return usage_error(&e),
    };
    let dir = current_dir();
    match cli.command {
        Command::Run(args) => run(args),
        Command::Risk { base } => guarded(|| engine::risk(&dir, VERSION, base.as_deref())),
        Command::Policy(args) => guarded(|| policy(args)),
        Command::Judge(args) => {
            let paired = matches
                .subcommand_matches("judge")
                .is_some_and(paired_in_order);
            guarded(|| judge(args, paired))
        }
        Command::NeedsPerson(args) => guarded(|| {
            needs_person::needs_person(&needs_person::Request {
                dir,
                pr: args.pr,
                target: args.target,
                post: args.post,
                only_failure: args.only_failure,
                needs: args.needs,
                path: std::env::var_os("PATH"),
            })
            .report
        }),
        Command::Describe => describe(),
        Command::Doctor { base } => guarded(|| {
            doctor::doctor(&doctor::Request {
                dir,
                version: VERSION.to_string(),
                path: std::env::var_os("PATH"),
                base,
            })
            .report
        }),
        Command::Hooks {
            action: HooksAction::Install { replace },
        } => guarded(|| hooks::install(&dir, replace).report),
        Command::Hooks {
            action: HooksAction::Uninstall,
        } => guarded(|| hooks::uninstall(&dir).report),
    }
}

/// Runs a command, printing a `not-run` report when it panics; the panic hook prints nothing.
fn guarded(command: impl FnOnce() -> Report) -> ExitCode {
    match std::panic::catch_unwind(AssertUnwindSafe(command)) {
        Ok(report) => emit(&report),
        Err(_) => emit(&internal_error(RunContext::default())),
    }
}

fn internal_error(context: RunContext) -> Report {
    Report::not_run(
        context,
        RunError::internal("garita stopped on an internal error"),
    )
}

fn describe() -> ExitCode {
    let json = std::panic::catch_unwind(|| garita_core::describe::describe(VERSION).to_json());
    let Ok(json) = json else {
        return emit(&internal_error(RunContext::default()));
    };
    if writeln!(std::io::stdout().lock(), "{json}").is_err() {
        let _ = writeln!(
            std::io::stderr().lock(),
            "garita: could not write describe to stdout"
        );
        return ExitCode::from(2);
    }
    ExitCode::SUCCESS
}

fn policy(args: PolicyArgs) -> Report {
    if args.base.is_none() && args.paths.is_empty() {
        let stdin = std::io::stdin();
        if stdin.is_terminal() {
            return Report::not_run(
                RunContext::default(),
                RunError::usage("give the query document on stdin, or --base and --path"),
            );
        }
        let flags = FlagInputs {
            work_tree: args.work_tree,
            offline: args.offline,
        };
        return engine::policy_document(stdin, flags);
    }
    let (Some(base), false) = (args.base, args.paths.is_empty()) else {
        return Report::not_run(
            RunContext::default(),
            RunError::usage(
                "without a query document, policy takes --base and at least one --path",
            ),
        );
    };
    let mut seen = std::collections::BTreeSet::new();
    if let Some(twice) = args.paths.iter().find(|p| !seen.insert(p.as_str())) {
        return Report::not_run(
            RunContext::default(),
            RunError::usage(format!("`{twice}` is asked twice")),
        );
    }
    engine::policy(&PolicyRequest {
        work_tree: args.work_tree,
        base,
        offline: args.offline,
        person: None,
        paths: args.paths,
        timeout: POLICY_TIMEOUT,
    })
}

/// Whether each `--path` is followed by its `--content` before the next `--path`.
fn paired_in_order(matches: &ArgMatches) -> bool {
    let at = |id: &str| -> Vec<usize> {
        matches
            .indices_of(id)
            .map(Iterator::collect)
            .unwrap_or_default()
    };
    let (paths, contents) = (at("paths"), at("contents"));
    paths.len() == contents.len()
        && paths
            .iter()
            .zip(&contents)
            .enumerate()
            .all(|(i, (p, c))| p < c && paths.get(i + 1).is_none_or(|next| c < next))
}

fn judge(args: JudgeArgs, paired: bool) -> Report {
    let flags = FlagInputs {
        work_tree: args.work_tree,
        offline: args.offline,
    };
    if args.base.is_none() && args.paths.is_empty() && args.contents.is_empty() {
        let stdin = std::io::stdin();
        if stdin.is_terminal() {
            return Report::not_run(
                RunContext::default(),
                RunError::usage(
                    "give the query document on stdin, or --base and --path with --content",
                ),
            );
        }
        return engine::judge_document(stdin, flags);
    }
    let usage = |message: &str| Report::not_run(RunContext::default(), RunError::usage(message));
    if !paired {
        return usage("each --path is followed by its own --content, before the next --path");
    }
    let (Some(base), false) = (args.base, args.paths.is_empty()) else {
        return usage(
            "without a query document, judge takes --base and at least one --path with its --content",
        );
    };
    let started = std::time::Instant::now();
    let pairs = args.paths.into_iter().zip(args.contents).collect();
    match engine::read_contents(pairs, std::io::stdin()) {
        Ok(paths) => engine::judge(&JudgeRequest {
            work_tree: flags.work_tree,
            base,
            offline: flags.offline,
            person: None,
            paths,
            timeout: garita_core::judge::CALL_TIMEOUT.saturating_sub(started.elapsed()),
        }),
        Err(error) => Report::not_run(RunContext::default(), error),
    }
}

fn current_dir() -> PathBuf {
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

/// Help and version print as usual; any other parser error is a `not-run` report.
fn usage_error(e: &clap::Error) -> ExitCode {
    if matches!(e.kind(), ErrorKind::DisplayHelp | ErrorKind::DisplayVersion) {
        let _ = e.print();
        return ExitCode::from(u8::try_from(e.exit_code()).unwrap_or(2));
    }
    let report = Report::not_run(RunContext::default(), RunError::usage(usage_message(e)));
    emit(&report)
}

/// The parser's one-line statement of what was wrong, without its usage block or tips.
fn usage_message(e: &clap::Error) -> String {
    if matches!(
        e.kind(),
        ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand | ErrorKind::MissingSubcommand
    ) {
        return "no command was given; `garita describe` lists the commands".to_string();
    }
    let rendered = e.render().to_string();
    let first = rendered.lines().next().unwrap_or_default().trim();
    first.strip_prefix("error: ").unwrap_or(first).to_string()
}

fn run(args: RunArgs) -> ExitCode {
    let trigger = Trigger::from(args.trigger);
    let dir = current_dir();
    let mut request = Request::new(dir, VERSION, trigger);
    request.base = args.base;
    request.actors = args.actors;
    request.checks = args.checks;
    request.files = match (args.files, args.rest.is_empty()) {
        (None, true) => None,
        (files, _) => Some(
            files
                .unwrap_or_default()
                .into_iter()
                .chain(args.rest)
                .collect(),
        ),
    };
    match std::panic::catch_unwind(|| engine::run(&request, &SystemClock)) {
        Ok(outcome) => emit(&outcome.report),
        Err(_) => emit(&internal_error(RunContext {
            trigger: Some(trigger),
            ..RunContext::default()
        })),
    }
}

fn emit(report: &Report) -> ExitCode {
    let mut stdout = std::io::stdout().lock();
    let printed = writeln!(stdout, "{}", engine::to_json(report)).and_then(|()| stdout.flush());
    if printed.is_err() {
        let _ = writeln!(
            std::io::stderr().lock(),
            "garita: could not write the report to stdout"
        );
        return ExitCode::from(2);
    }
    ExitCode::from(report.exit_code())
}

#[cfg(test)]
mod tests;
