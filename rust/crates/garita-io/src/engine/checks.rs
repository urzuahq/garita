//! Which definition of each check a run uses: the merge base's for a check its policy requires
//! (RFC-3 §3), the change's own for every other.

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

/// The checks a run may use, in the head's order with the merge base's required checks the head
/// lacks at the end.
pub struct Checks<'a> {
    list: Vec<Owned<'a>>,
    /// The names the merge base requires at the trigger; `None` without a readable base policy.
    required: Option<Vec<&'a str>>,
}

impl<'a> Checks<'a> {
    pub fn new(head: &'a Config, base: Option<&'a Config>, trigger: Trigger) -> Self {
        let Some(base) = base else {
            return Self {
                list: owned_by(head),
                required: None,
            };
        };
        let required: Vec<&Check> = required_by(base, trigger).collect();
        let from_base = |name: &str| required.iter().copied().find(|c| c.name == name);
        let mut list: Vec<Owned<'a>> = head
            .checks
            .iter()
            .map(|check| match from_base(&check.name) {
                Some(check) => Owned {
                    config: base,
                    check,
                },
                None => Owned {
                    config: head,
                    check,
                },
            })
            .collect();
        list.extend(
            required
                .iter()
                .filter(|c| head.check(&c.name).is_none())
                .map(|check| Owned {
                    config: base,
                    check,
                }),
        );
        Self {
            list,
            required: Some(required.iter().map(|c| c.name.as_str()).collect()),
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = Owned<'a>> + '_ {
        self.list.iter().copied()
    }

    pub fn find(&self, name: &str) -> Option<Owned<'a>> {
        self.iter().find(|o| o.check.name == name)
    }

    /// The names the merge base requires at the trigger; `None` without a readable base policy.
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

/// A finding for each check the merge base requires at `trigger` that the head drops or defines
/// otherwise, counting the top-level keys a check inherits; only for checks `used` says were.
pub fn from_base(
    head: &Config,
    base: &Config,
    trigger: Trigger,
    used: impl Fn(&str) -> bool,
) -> Vec<Finding> {
    let path = config_file::PATH;
    required_by(base, trigger)
        .filter(|b| used(&b.name))
        .filter_map(|b| {
            let edit = match head.check(&b.name) {
                None => "removes it from",
                Some(h) if same(head, h, base, b, trigger) => return None,
                Some(_) => "edits its entry, or a top-level key it inherits, in",
            };
            let message = format!(
                "the merge base requires `{}` at `{}`, and this change {edit} {path}; \
                 the merge base's definition is used until the change merges",
                b.name,
                trigger.as_str()
            );
            Some(run_file_finding(
                Severity::Info,
                "risk/check-from-base",
                Some(path.to_string()),
                message,
            ))
        })
        .collect()
}

fn same(head: &Config, h: &Check, base: &Config, b: &Check, trigger: Trigger) -> bool {
    h == b
        && head.trigger(trigger) == base.trigger(trigger)
        && head.budgets.on_exceed == base.budgets.on_exceed
        && head.on_exceed(h) == base.on_exceed(b)
        && head.on_crash == base.on_crash
        && head.timeout(h, trigger) == base.timeout(b, trigger)
}
