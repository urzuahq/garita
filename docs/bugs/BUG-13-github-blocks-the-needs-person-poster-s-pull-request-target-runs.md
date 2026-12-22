---
Stable-Id: 01MAF857944RVPY4TZNCZWDNWE
Status: Open
Found-in: the needs-person workflow's runs on #208
---
# 13 — GitHub blocks the needs-person poster's pull_request_target runs

## What was wrong

Every `pull_request_target` run of `.github/workflows/needs-person.yml` ends in `startup_failure` with no jobs: 20 of 20, from the first on 2026-12-16 to 2026-12-22. The run page says why, and the API does not: "GitHub restricts `pull_request_target` on public repositories by default. To allow the event trigger, configure an Actions policy." The workflow file is valid, and its `push`, `schedule` and `workflow_run` runs succeed.

So opening or pushing to a pull request does not judge it. `garita/needs-person` is missing on the head until a push to `main`, a review or the 30-minute schedule judges it. Nothing passes that should fail: a head with no status has not met a required one.

## Why nothing caught it

GitHub's default took effect in December 2026, after RFC-11 open question 5 chose the trigger, and the workflow merged on 2026-12-16 without a run on that event having succeeded. The other triggers posted statuses, so the poster looked healthy.

## Fix

The repository needs an Actions policy that allows the event for this one file. That is a security setting, so the maintainer applies it. RFC-11 stays as accepted, since `pull_request_target` is the trigger it names. The rule is an allow list, so it names all four of the workflow's events: leaving one out would stop that trigger.

```sh
gh api -X POST repos/urzuahq/garita/actions/policies --input - <<'JSON'
{
  "name": "needs-person events",
  "enforcement": "active",
  "conditions": {
    "workflow_path": { "include": [".github/workflows/needs-person.yml"], "exclude": [] }
  },
  "rules": [
    {
      "type": "restrict_action_events",
      "parameters": {
        "allowed_events": ["pull_request_target", "push", "schedule", "workflow_run"]
      }
    }
  ]
}
JSON
```

It is fixed when a `pull_request_target` run posts `garita/needs-person`, and a `push`, a `schedule` and a `workflow_run` run still succeed under the policy. Deleting the policy restores the default.

The event is safe for this workflow because the run takes its file from `main`, builds garita from `main`, and runs nothing from the head (RFC-11 §6).

## References

- RFC-11 §6 and open question 5; MILE-13; #187.
- GitHub's documentation: "Securely using pull_request_target" and "REST API endpoints for GitHub Actions policies".

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-22 | Filed, `Status: Open`. **Why:** the poster has never run on a pull request's own events. | structural |
