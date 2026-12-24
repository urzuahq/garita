---
Stable-Id: 01MAK8GYFHDQM4V25HJ9DZ2HK6
Status: Open
Found-in: a run on a filesystem that folds case, while testing #240
Realized-by:
---
# 17 — clean-tree refuses a committed ignore file whose name is in another case

## What was wrong

On a filesystem that folds case, such as a Mac's default disk, `clean-tree` fails on a repository that commits an ignore or attributes file whose name is in another case, for example `src/.GITIGNORE`, even when nothing was changed. The finding names `src/.gitignore`, a path nobody wrote, and says the tree does not hold it.

On such a disk git opens `src/.GITIGNORE` when it looks for `src/.gitignore`, so the file does decide what git ignores there and does not on Linux. Failing is the safe side, and it never passes a tree it should fail. The message is what misleads: it should name the committed file and say why it counts as an ignore file on this disk. Whether such a tree should fail at all is open.

A file with that name that is not committed is reported correctly, once, under its own name.

## Why nothing caught it

`unheld_controls` looks for the exact name `.gitignore` among the tree's paths and then asks the filesystem, which folds. The tests cover an uncommitted file in another case, never a committed one, and pull requests run no test on a filesystem that folds case.

## References

- To reproduce on Linux: mount a tmpfs with `-o casefold`, `chattr +F` an empty directory, commit `src/.GITIGNORE` in a repository there, and run `clean-tree`.
- BUG-12, which gave one finding for one file; RFC-1 §10.

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-24 | Filed, `Status: Open`. **Why:** found while checking `clean-tree` on a disk that folds case, after the 0.7.0 release's macOS test failed. | structural |
