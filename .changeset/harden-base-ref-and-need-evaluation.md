---
default: patch
---

garita reads a change's base, its links and its records more strictly, and asks for a person where it used to guess.

- **The base.** A full ref is that ref or nothing, with or without a suffix such as `~0`. A short name that several refs hold, and a tag that has a remote branch's name, are refused: name the full ref, such as `refs/remotes/origin/main`. A change with several merge bases has no readable class until the base is merged into its branch.
- **Symbolic links and submodules.** An added or changed link needs a person unless it leads in one step to a file of the repository. So do a link whose file the change takes away, and an added or changed submodule. Each shows as `risk-link` in `risk.matched_by`. An approval does not turn `garita/needs-person` green for one yet.
- **Records.** `garita needs-person` asks for a person when the needs report says a record could not be read. Other findings stay with the check that made them.
- **Names** from a change or a needs report are printed with control, direction and invisible characters, backticks, `@`, `<`, `>` and the middle of a Markdown link escaped in `garita needs-person`.
- **`test-weakening`** also sees `#[cfg(any())]` and its like, `it["skip"]`, `pytestmark` and `collect_ignore`.
