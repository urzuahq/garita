---
default: minor
---

`garita needs-person` meets a content-based need from the logins the need lists: one current approval of the head from a listed login, never from a bot, the change's author or the last pusher. The list counts only when the commit in the need's `resolved_at` is one of the target branch's own, not one that came in on a merged branch. A need that lists no logins is met by nobody, and garita no longer reads a GitHub team of that name. Before, any need with `logins` stayed unmet whoever approved. When a member's approval is passed over because they pushed the head, the status now says so first, with what clears it.
