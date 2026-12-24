//! Which definition of each check a run uses: the target branch tip's for a check its policy
//! requires, the merge base's for one only its policy requires (RFC-3 §3), the change's own for
//! every other.

use garita_core::config::{Check, Config};
use garita_core::report::{Finding, Severity, Trigger};

use super::finding::run_file_finding;
use crate::config_file;

/// A check with the config whose top-level keys it inherits.
#[derive(Debug, Clone, Copy)]
pub struct Owned<'a> {
    pub config: &'a Config,
    pub check: &'a Check,
}

/// The checks a run may use, in the head's order with the required checks the head lacks at the
/// end: the merge base's, then the ones only the tip requires.
pub struct Checks<'a> {
    list: Vec<Owned<'a>>,
    /// The names the policies require at the trigger; `None` without a readable base policy.
    required: Option<Vec<&'a str>>,
}

impl<'a> Checks<'a> {
    /// `tip` is the base ref's tip's config: a check it requires uses its definition, so a change
    /// cut before the target branch tightened a check cannot run the older one.
    pub fn new(
        head: &'a Config,
        base: Option<&'a Config>,
        tip: Option<&'a Config>,
        trigger: Trigger,
    ) -> Self {
        let Some(base) = base else {
            return Self {
                list: owned_by(head),
                required: None,
            };
        };
        let mut required: Vec<Owned<'a>> = required_by(base, trigger)
            .map(|check| Owned {
                config: base,
                check,
            })
            .collect();
        if let Some(config) = tip {
            for check in required_by(config, trigger) {
                let tip = Owned { config, check };
                match required.iter_mut().find(|o| o.check.name == check.name) {
                    Some(from_base) => *from_base = tip,
                    None => required.push(tip),
                }
            }
        }
        let from_policy = |name: &str| required.iter().copied().find(|o| o.check.name == name);
        let mut list: Vec<Owned<'a>> = head
            .checks
            .iter()
            .map(|check| {
                from_policy(&check.name).unwrap_or(Owned {
                    config: head,
                    check,
                })
            })
            .collect();
        list.extend(
            required
                .iter()
                .copied()
                .filter(|o| head.check(&o.check.name).is_none()),
        );
        Self {
            list,
            required: Some(required.iter().map(|o| o.check.name.as_str()).collect()),
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = Owned<'a>> + '_ {
        self.list.iter().copied()
    }

    pub fn find(&self, name: &str) -> Option<Owned<'a>> {
        self.iter().find(|o| o.check.name == name)
    }

    /// The names the policies require at the trigger; `None` without a readable base policy.
    pub fn required_names(&self) -> Option<&[&'a str]> {
        self.required.as_deref()
    }
}

fn owned_by(config: &Config) -> Vec<Owned<'_>> {
    config
        .checks
        .iter()
        .map(|check| Owned { config, check })
        .collect()
}

/// The checks `config` runs at `trigger` that can block.
pub fn required_by(config: &Config, trigger: Trigger) -> impl Iterator<Item = &Check> {
    config
        .checks
        .iter()
        .filter(move |c| c.on.contains(&trigger) && !c.advisory)
}

/// Whether a class that requires up to system `requires` counts `check` among its required
/// checks: a System 1 check only when the class requires System 1 and the check is enforced.
pub fn counts(check: &Check, requires: Option<u8>) -> bool {
    check.system() == 0 || (check.enforces() && requires.is_some_and(|r| r >= check.system()))
}

/// A finding for each check the merge base requires at `trigger`, and `tip` does not, that the
/// head drops or defines otherwise, counting the top-level keys a check inherits; only for checks
/// `used` says were. The run takes its trigger settings from `tip` when there is one, so a head
/// that matches either policy's has not changed them.
pub fn from_base(
    head: &Config,
    base: &Config,
    tip: Option<&Config>,
    trigger: Trigger,
    used: impl Fn(&str) -> bool,
) -> Vec<Finding> {
    let path = config_file::PATH;
    let at_tip: Vec<&str> = tip
        .into_iter()
        .flat_map(|tip| required_by(tip, trigger))
        .map(|c| c.name.as_str())
        .collect();
    differing(head, base, tip.unwrap_or(base), trigger, |name| {
        used(name) && !at_tip.contains(&name)
    })
    .into_iter()
    .map(|(name, dropped)| {
        let edit = if dropped {
            "removes it from"
        } else {
            "edits its entry, or a top-level key it inherits, in"
        };
        from_policy(format!(
            "the merge base requires `{name}` at `{}`, and this change {edit} {path}; \
                 the merge base's definition is used until the change merges",
            trigger.as_str()
        ))
    })
    .collect()
}

/// A finding for each check `tip` requires at `trigger` that the head lacks or defines otherwise,
/// counting the top-level keys and trigger settings a check inherits; only for checks `used` says
/// were.
pub fn from_tip(
    head: &Config,
    tip: &Config,
    trigger: Trigger,
    used: impl Fn(&str) -> bool,
) -> Vec<Finding> {
    let path = config_file::PATH;
    differing(head, tip, tip, trigger, used)
        .into_iter()
        .map(|(name, lacks)| {
            let edit = if lacks {
                "lacks it in"
            } else {
                "defines it, or a top-level key or trigger setting it inherits, otherwise in"
            };
            from_policy(format!(
                "the target branch requires `{name}` at `{}`, and this change {edit} {path}; \
                 the target branch's definition and trigger settings are used until the change \
                 merges",
                trigger.as_str()
            ))
        })
        .collect()
}

/// The checks `policy` requires at `trigger` that `used` says were and the head defines
/// otherwise, each with whether the head lacks it; `settings` is the config whose trigger settings
/// the run uses.
fn differing<'a>(
    head: &Config,
    policy: &'a Config,
    settings: &Config,
    trigger: Trigger,
    used: impl Fn(&str) -> bool,
) -> Vec<(&'a str, bool)> {
    required_by(policy, trigger)
        .filter(|p| used(&p.name))
        .filter_map(|p| match head.check(&p.name) {
            None => Some((p.name.as_str(), true)),
            Some(h) if same(head, h, policy, p, settings, trigger) => None,
            Some(_) => Some((p.name.as_str(), false)),
        })
        .collect()
}

fn from_policy(message: String) -> Finding {
    run_file_finding(
        Severity::Info,
        "risk/check-from-base",
        Some(config_file::PATH.to_string()),
        message,
    )
}

/// Whether the head defines `b` as `base` does, each setting it inherits being `base`'s or
/// `settings`'s.
fn same(
    head: &Config,
    h: &Check,
    base: &Config,
    b: &Check,
    settings: &Config,
    trigger: Trigger,
) -> bool {
    let inherited = |same: &dyn Fn(&Config) -> bool| same(base) || same(settings);
    h == b
        && inherited(&|c| head.trigger(trigger) == c.trigger(trigger))
        && inherited(&|c| head.budgets.on_exceed == c.budgets.on_exceed)
        && inherited(&|c| head.on_exceed(h) == c.on_exceed(b))
        && inherited(&|c| head.on_crash == c.on_crash)
        && inherited(&|c| head.timeout(h, trigger) == c.timeout(b, trigger))
}
