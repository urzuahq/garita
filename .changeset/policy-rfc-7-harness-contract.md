---
default: minor
---

`garita policy` speaks agent-cli-kit RFC-7's harness contract. It reads the query document (§3) on stdin when neither `--base` nor `--path` is given: `query` must be `policy`, `base` a full commit id, and `person` a login or null, which the answer echoes. garita's pins `git_dir`, `work_tree` and `root_id` are its own keys there, each given once, in the document or as its flag. A `judge` query, `content` in a policy query, a path given twice, an unknown key, an empty path list or a document over 8 MiB answers `not-run` with `error_kinds: ["usage"]`. The flags keep working beside it.

The answer follows the policy report (§4), and the output shape changes. Each entry's `mode` is now `kind`, with no alias, and an `ask` entry carries `whom`; `ask` is still not honoured, so every path that needs a person is `refuse`. `policy` gains `schema: 1`, `base` and `person`, and drops `tip`, which `base` replaces; `merge_base`, `class`, `source` and `matched_by` stay as garita's own keys. `examined` counts `paths`. When any entry is not `allow` the report is `fail`, `blocking` and exits 1; otherwise it passes and exits 0.

`garita describe` declares `policy`'s stdin as `{format: json}` and the queries it answers as `queries: ["policy"]`, the key RFC-7 §9 reserves. The RFC-7 draft schemas are vendored under the contract tests' `drafts/`, with their own SHA256SUMS, and `make contract` validates garita's policy reports and query documents against them.
