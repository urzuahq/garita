//! Native tools (RFC-2 §6): a tool that meets the agent CLI contract, read through its
//! `describe` and its gate report rather than through an adapter.

use serde_json::{Map, Value};

use crate::adapter::{Outcome, ParseContext, Parsed, ToolFinding, ToolOutput, nonzero};
use crate::describe::CONTRACT_VERSION;
use crate::report::{CheckKind, ErrorKind, Examined, RunError, Severity};

/// The gate command run when a tool describes one by this name.
pub const GATE_COMMAND: &str = "check";
/// The gate command that answers an agent-cli-kit RFC-7 judge query on stdin.
pub const JUDGE_COMMAND: &str = "judge";
pub const SCOPE_PATHS: &str = "paths";
pub const SCOPE_BASE_REF: &str = "base-ref";
/// The option a gate command declares when it judges one path's proposed content on stdin.
pub const STDIN_PATH: &str = "--stdin-path";
/// The option a gate command declares when it reads the change's actors from a file the CI host
/// wrote; garita forwards the path and never reads the file.
pub const ACTORS_OPTION: &str = "--actors";

/// What garita reads from a tool's `describe` (agent-cli-kit RFC-1 §3); other keys are ignored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Description {
    pub name: String,
    pub version: String,
    pub contract_version: String,
    /// The repo-relative paths of the tool's configuration files.
    pub config: Vec<String>,
    pub commands: Vec<DescribedCommand>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DescribedCommand {
    pub name: String,
    pub profile: String,
    pub scopes: Vec<String>,
    /// `None` when the command states no kind or one garita does not know.
    pub kind: Option<CheckKind>,
    /// The names of the options among its `args`.
    pub options: Vec<String>,
}

impl DescribedCommand {
    pub fn accepts(&self, scope: &str) -> bool {
        self.scopes.iter().any(|s| s == scope)
    }

    pub fn takes(&self, option: &str) -> bool {
        self.options.iter().any(|o| o == option)
    }
}

/// Reads `describe`'s stdout; the error says what is missing or malformed.
pub fn read_describe(stdout: &str) -> Result<Description, String> {
    let value: Value = serde_json::from_str(stdout.trim())
        .map_err(|e| format!("its output is not one JSON object: {e}"))?;
    let object = value.as_object().ok_or("its output is not a JSON object")?;
    let text = |key: &str| -> Result<String, String> {
        object
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| format!("`{key}` is missing or not a string"))
    };
    let commands = object
        .get("commands")
        .and_then(Value::as_array)
        .ok_or("`commands` is missing or not an array")?
        .iter()
        .enumerate()
        .map(|(i, c)| described_command(c).map_err(|e| format!("commands[{i}]: {e}")))
        .collect::<Result<Vec<_>, _>>()?;
    let config = match object.get("config") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|c| c.get("path").and_then(Value::as_str).map(str::to_string))
            .collect::<Option<Vec<_>>>()
            .ok_or("`config` holds an entry with no `path` string")?,
        Some(_) => return Err("`config` is not an array".to_string()),
    };
    Ok(Description {
        name: text("name")?,
        version: text("version")?,
        contract_version: text("contract_version")?,
        config,
        commands,
    })
}

fn described_command(value: &Value) -> Result<DescribedCommand, String> {
    let object = value.as_object().ok_or("not an object")?;
    let text = |key: &str| -> Result<String, String> {
        object
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| format!("`{key}` is missing or not a string"))
    };
    let scopes = match object.get("scopes") {
        Some(Value::Array(items)) => items
            .iter()
            .map(|s| s.as_str().map(str::to_string))
            .collect::<Option<Vec<_>>>()
            .ok_or("`scopes` holds a value that is not a string")?,
        _ => return Err("`scopes` is missing or not an array".to_string()),
    };
    let kind = object
        .get("kind")
        .and_then(Value::as_str)
        .and_then(|k| CheckKind::ALL.into_iter().find(|c| c.as_str() == k));
    let options = object
        .get("args")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|a| a.get("kind").and_then(Value::as_str) == Some("option"))
        .filter_map(|a| a.get("name").and_then(Value::as_str).map(str::to_string))
        .collect();
    Ok(DescribedCommand {
        name: text("name")?,
        profile: text("profile")?,
        scopes,
        kind,
        options,
    })
}

/// The major of a `<major>.<minor>` contract version.
fn major(version: &str) -> Option<u64> {
    let (major, minor) = version.split_once('.')?;
    minor.parse::<u64>().ok()?;
    major.parse().ok()
}

impl Description {
    /// `Err` with a message naming both versions when the majors differ, or the tool's
    /// version cannot be read: garita never guesses at a report it does not understand.
    pub fn compatible(&self) -> Result<(), String> {
        let theirs = &self.contract_version;
        match (major(theirs), major(CONTRACT_VERSION)) {
            (Some(a), Some(b)) if a == b => Ok(()),
            (Some(_), _) => Err(format!(
                "{} {} speaks agent CLI contract {theirs} and garita reads contract \
                 {CONTRACT_VERSION}; a different major is not read",
                self.name, self.version
            )),
            (None, _) => Err(format!(
                "{} {} gives contract version `{theirs}`, which is not `<major>.<minor>`; \
                 garita reads contract {CONTRACT_VERSION}",
                self.name, self.version
            )),
        }
    }

    /// The gate command named `judge`, when the tool describes one.
    pub fn judge(&self) -> Option<&DescribedCommand> {
        self.commands
            .iter()
            .find(|c| c.profile == "gate" && c.name == JUDGE_COMMAND)
    }

    /// The gate command a native check runs: the one named `check`, else the only one.
    pub fn gate(&self) -> Result<&DescribedCommand, String> {
        let gates: Vec<&DescribedCommand> = self
            .commands
            .iter()
            .filter(|c| c.profile == "gate")
            .collect();
        if let Some(check) = gates.iter().find(|c| c.name == GATE_COMMAND) {
            return Ok(check);
        }
        match gates.as_slice() {
            [one] => Ok(one),
            [] => Err(format!(
                "{} describes no command in the gate profile, so it has nothing a check can run",
                self.name
            )),
            many => {
                let names: Vec<String> = many.iter().map(|c| format!("`{}`", c.name)).collect();
                Err(format!(
                    "{} describes several gate commands ({}) and none named `{GATE_COMMAND}`",
                    self.name,
                    names.join(", ")
                ))
            }
        }
    }
}

/// What a native check is given, as agent-cli-kit RFC-3 §6 passes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    /// The tool's own default.
    Default,
    Base(String),
    Paths(Vec<String>),
}

/// Whether a run on `input` passes `actors` to `command`: only a base-ref run, and only a
/// command that declares the option.
pub fn forwards_actors(command: &DescribedCommand, input: &Input) -> bool {
    matches!(input, Input::Base(_)) && command.takes(ACTORS_OPTION)
}

/// `program`, the command's words, then the input; a dash-led path gets `./` so it is not
/// read as an option. `actors` is joined to its option, and given only where
/// [`forwards_actors`] says.
pub fn argv(
    program: &str,
    command: &DescribedCommand,
    input: &Input,
    actors: Option<&str>,
) -> Vec<String> {
    let mut argv = vec![program.to_string()];
    argv.extend(command.name.split_whitespace().map(str::to_string));
    match input {
        Input::Default => {}
        Input::Base(base) => {
            argv.push("--base".to_string());
            argv.push(base.clone());
            if let Some(actors) = actors.filter(|_| forwards_actors(command, input)) {
                argv.push(format!("{ACTORS_OPTION}={actors}"));
            }
        }
        Input::Paths(paths) => argv.extend(paths.iter().map(|p| {
            if p.starts_with('-') {
                format!("./{p}")
            } else {
                p.clone()
            }
        })),
    }
    argv
}

/// `program`, the command's words, and the one path whose proposed content is on stdin; the
/// path is joined to its option so a dash-led path stays one.
pub fn stdin_argv(program: &str, command: &DescribedCommand, path: &str) -> Vec<String> {
    let mut argv = argv(program, command, &Input::Default, None);
    argv.push(format!("{STDIN_PATH}={path}"));
    argv
}

/// How a native check's report is read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reader {
    /// The tool's name from its `describe`, which prefixes its rule ids.
    pub tool: String,
    pub kind: Option<CheckKind>,
}

impl Reader {
    /// Reads the gate report: exit 2, or a `not-run` status at exit 0, is not-run, a report that blocks
    /// blocks whatever the exit code, a report naming another tool is unrecognized, and
    /// anything else that cannot be read is treated as RFC-2 §3 treats output an adapter cannot
    /// read.
    pub fn parse(&self, output: &ToolOutput<'_>, _context: &ParseContext<'_>) -> Parsed {
        let tool = self.tool.as_str();
        let Some(exit) = output.exit_code else {
            return Parsed::killed();
        };
        let report = serde_json::from_str::<Value>(output.stdout.trim()).ok();
        let report = report.as_ref().and_then(Value::as_object);
        let status = report.and_then(|r| r.get("status")).and_then(Value::as_str);
        if exit == 2 || (exit == 0 && status == Some("not-run")) {
            return not_run(tool, report);
        }
        let named = report
            .and_then(|r| r.get("tool"))
            .and_then(|t| t.get("name"))
            .and_then(Value::as_str);
        if named.is_some_and(|name| name != tool) {
            return Parsed::unrecognized(tool, exit, output);
        }
        let read = match (exit, report) {
            (0 | 1, Some(report)) => gate_report(tool, report, exit == 1),
            (0 | 1, None) => Err("its output is not one JSON object".to_string()),
            (code, _) => Err(format!("exit code {code} is not one the contract defines")),
        };
        match read {
            Ok(parsed) => parsed.blocking_on_failure(tool, Some(exit)),
            Err(reason) if exit == 0 => Parsed::crashed(format!(
                "{tool} exited 0 with a report garita cannot read: {reason}"
            )),
            Err(_) => Parsed::unrecognized(tool, exit, output),
        }
    }
}

fn not_run(tool: &str, report: Option<&Map<String, Value>>) -> Parsed {
    let said = report.and_then(|r| r.get("error")).and_then(Value::as_str);
    let message = match said {
        Some(error) => format!("{tool} could not run: {error}"),
        None => format!("{tool} exited with code 2: it could not run"),
    };
    let mut kinds: Vec<ErrorKind> = report
        .and_then(|r| r.get("error_kinds"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|k| match k.as_str()? {
            "usage" => Some(ErrorKind::Usage),
            "config" => Some(ErrorKind::Config),
            "environment" => Some(ErrorKind::Environment),
            "internal" => Some(ErrorKind::Internal),
            _ => None,
        })
        .collect();
    kinds.sort_unstable();
    kinds.dedup();
    let mut reason = RunError::environment(message);
    if !kinds.is_empty() {
        reason.kinds = kinds;
    }
    Parsed {
        outcome: Outcome::NotRun { reason },
        findings: Vec::new(),
        examined: Examined::new(),
        notable: Vec::new(),
    }
}

fn gate_report(tool: &str, report: &Map<String, Value>, failed: bool) -> Result<Parsed, String> {
    if report.get("status").and_then(Value::as_str).is_none() {
        return Err("`status` is missing or not a string".to_string());
    }
    let blocking = report
        .get("blocking")
        .and_then(Value::as_bool)
        .ok_or("`blocking` is missing or not a boolean")?;
    if blocking && !failed {
        return Ok(blocking_at_zero(tool, report));
    }
    if failed && !blocking {
        return Err("`blocking` is false but the exit code is 1".to_string());
    }
    judged(tool, report, blocking)
}

/// A report that says it blocks blocks, whatever its exit code says (RFC-2 §3).
fn blocking_at_zero(tool: &str, report: &Map<String, Value>) -> Parsed {
    let mismatch = ToolFinding {
        severity: Severity::Error,
        rule: format!("{tool}/exit-mismatch"),
        file: None,
        line: None,
        column: None,
        message: format!("{tool} reported `blocking: true` but exited 0"),
        fix: None,
    };
    let mut parsed = judged(tool, report, true).unwrap_or_else(|_| Parsed {
        outcome: Outcome::Findings,
        findings: Vec::new(),
        examined: Examined::new(),
        notable: Vec::new(),
    });
    parsed.outcome = Outcome::Findings;
    parsed.findings.push(mismatch);
    parsed
}

fn judged(tool: &str, report: &Map<String, Value>, blocking: bool) -> Result<Parsed, String> {
    let examined = examined(report.get("examined"))?;
    let findings = report
        .get("findings")
        .and_then(Value::as_array)
        .ok_or("`findings` is missing or not an array")?
        .iter()
        .enumerate()
        .map(|(i, f)| finding(tool, f, blocking).map_err(|e| format!("findings[{i}]: {e}")))
        .collect::<Result<Vec<_>, _>>()?;
    let outcome = if !findings.is_empty() {
        Outcome::Findings
    } else if examined.values().all(|n| *n == 0) {
        Outcome::Nothing
    } else {
        Outcome::Clean
    };
    Ok(Parsed {
        outcome,
        findings,
        examined,
        notable: Vec::new(),
    })
}

fn examined(value: Option<&Value>) -> Result<Examined, String> {
    let object = value
        .and_then(Value::as_object)
        .ok_or("`examined` is missing or not an object")?;
    object
        .iter()
        .map(|(unit, n)| {
            n.as_u64()
                .map(|n| (unit.clone(), n))
                .ok_or_else(|| format!("`examined.{unit}` is not a non-negative integer"))
        })
        .collect()
}

/// A finding as the tool printed it, its rule prefixed with the tool's name (agent-cli-kit
/// RFC-3 §5). Whether a finding blocks is the tool's decision, so a report that does not block
/// carries no `error`.
fn finding(tool: &str, value: &Value, blocking: bool) -> Result<ToolFinding, String> {
    let object = value.as_object().ok_or("not an object")?;
    let text = |key: &str| -> Result<&str, String> {
        object
            .get(key)
            .and_then(Value::as_str)
            .ok_or_else(|| format!("`{key}` is missing or not a string"))
    };
    let severity = match text("severity")? {
        "error" if blocking => Severity::Error,
        "error" | "warning" => Severity::Warning,
        "info" => Severity::Info,
        other => {
            return Err(format!(
                "`severity` `{other}` is not error, warning or info"
            ));
        }
    };
    let position = |key: &str| -> Result<Option<std::num::NonZeroU64>, String> {
        match object.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => v
                .as_u64()
                .and_then(nonzero)
                .map(Some)
                .ok_or_else(|| format!("`{key}` is not an integer of at least 1")),
        }
    };
    let file = match object.get("file") {
        None | Some(Value::Null) => None,
        Some(Value::String(f)) => Some(f.clone()),
        Some(_) => return Err("`file` is not a string".to_string()),
    };
    let fix = match (object.get("fix_argv"), object.get("fix")) {
        (Some(Value::Array(words)), _) => words
            .iter()
            .map(|w| w.as_str().map(str::to_string))
            .collect::<Option<Vec<_>>>(),
        (_, Some(Value::String(fix))) => crate::argv::split(fix).ok(),
        _ => None,
    };
    Ok(ToolFinding {
        severity,
        rule: format!("{tool}/{}", text("rule")?),
        file,
        line: position("line")?,
        column: position("column")?,
        message: text("message")?.to_string(),
        fix: fix.filter(|f| !f.is_empty()),
    })
}

#[cfg(test)]
mod tests;
