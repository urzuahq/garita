---
default: minor
---

`garita needs-person` meets a content-based need from the logins the need lists: one current approval of the head from a listed login, never from a bot, the change's author or the last pusher. The list counts only when the commit in the need's `resolved_at` is on the target branch. A need that lists no logins is still met by GitHub's team of that name. Before, any need with `logins` stayed unmet whoever approved.
