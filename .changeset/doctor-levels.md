---
default: patch
---

`.garita/config.yaml` takes a `doctor` section with a `levels` mapping that sets the level of a `garita doctor` finding: `doctor: { levels: { codeowners-drift: warning } }`, where the value is `info`, `warning` or `error`. Only `codeowners-drift` can be set for now. Naming any other finding, or an id that is no finding, is a configuration error that names the key. A level set there wins over the one `enforce` gives, so with no key `doctor/codeowners-drift` is still an `error` under `enforce: true` and a `warning` under `enforce: false`. `garita doctor` reads the section from the target branch's tip, like `risk`.
