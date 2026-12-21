---
default: minor
---

A repository can release `.github/workflows/**` from the built-in protected set with `risk.release_builtin: [".github/workflows/**"]` (RFC-9 §2a). A released workflow path takes the class the policy's `match` and `default` give it, and a pattern named in `risk.protected` still protects it, for example the release workflows and any workflow they call. Only that one pattern can be released: `.garita/**` and the TLA+ and Quint spec patterns stay built-in protected, and naming any other string is a configuration error. The run report's `risk` lists the released patterns under `released`, `garita doctor` reports `doctor/builtin-released` (info), and the doctor's CODEOWNERS coverage no longer asks for an owner of a released pattern. In session, `garita policy` still refuses a write to a built-in path, released or not.
