---
default: minor
---

`garita needs-person` meets a content-based need from the logins the need lists: one current approval of the head from a listed login, never from a bot, the change's author or the last pusher. The list counts only when the commit in the need's `resolved_at` is on the target branch. A need that lists no logins is still met by GitHub's team of that name. Before, any need with `logins` stayed unmet whoever approved. When a member's approval is passed over because they pushed the head, the status now says so first, with what clears it.
