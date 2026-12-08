---
default: minor
---

`garita run --actors <file>` forwards a file the CI host wrote, such as the pull request's author and approvers, to native checks as `--actors=<absolute path>`. Only a run with a base ref passes it, and only to a native check whose gate command declares `--actors` in its `describe`, as urzua 0.4.17's does; runs on paths or the tool's default, native checks that do not declare it, and adapter checks run unchanged, and `garita judge` never passes it. garita never reads the file: it checks only that it is a regular file outside the work tree, and refuses one inside the work tree, followed through a symlink or not, as a usage error, since a change under review could have committed it. When no check is given the file the run reports an `actors-unused` info finding. `garita describe` lists the flag.
