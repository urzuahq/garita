---
default: patch
---

Hardened how `garita` resolves a change's base and evaluates its needs. The base ref is resolved to a full remote ref and a bare name that more than one ref namespace holds is refused; a change with more than one merge base with its base is treated as unreadable; a record finding that cannot be read counts as needing a person; an added symlink is judged by the paths it exposes as well as by the link itself. Names from a needs report are escaped where garita prints them, garita's own config now fails on a crashed check, and `test-weakening` recognises a few more ways a test is disabled.
</content>
