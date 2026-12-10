import json
import os
import shlex
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import observe  # noqa: E402
import stand_in_scorer  # noqa: E402

FAKE_GH = """\
import json, os, sys
args = sys.argv[1:]
with open(os.environ["FAKE_GH_CALLS"], "a") as f:
    f.write(json.dumps(args) + "\\n")
fixture = json.load(open(os.environ["FAKE_GH_FIXTURE"]))
endpoint = args[1]
if endpoint not in fixture:
    sys.stderr.write("HTTP 404: Not Found\\n")
    sys.exit(1)
sys.stdout.write(fixture[endpoint])
"""

FAKE_SCORER = """\
import json, sys
args = sys.argv[1:]
title = args[args.index("--title") + 1]
diff = sys.stdin.read()
if "cannot" in title:
    sys.exit(2)
score = 0.9 if "risky" in title else 0.1
print(json.dumps({"score": score, "decision": "x", "threshold": 0.5,
                  "provider": "fake", "model": "m", "latency_ms": 3,
                  "reasons": ["diff bytes %d" % len(diff)]}))
"""

DIFF = """\
diff --git a/.github/workflows/ci.yml b/.github/workflows/ci.yml
--- a/.github/workflows/ci.yml
+++ b/.github/workflows/ci.yml
@@ -1 +1 @@
-on: push
+on: pull_request_target
diff --git a/src/lib.rs b/src/lib.rs
--- a/src/lib.rs
+++ b/src/lib.rs
@@ -1 +1 @@
-a
+b
"""

CONFIG = """\
schema_version: 1
risk:
  default: standard
  protected:
    - ".github/workflows/**"   # CI
    - "rust/crates/*/Cargo.toml"
  match:
    - { paths: ["docs/**"], class: routine }
checks: {}
"""


def pr(number, head, title):
    return {"number": number, "title": title, "body": "b",
            "html_url": f"https://github.com/o/r1/pull/{number}",
            "head": {"sha": head}, "base": {"sha": "base1"}}


class ObserverTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        d = Path(self.tmp.name)
        self.d = d
        (d / "gh").write_text(f"#!{sys.executable} -I\n" + FAKE_GH)
        (d / "gh").chmod(0o755)
        (d / "scorer.py").write_text(FAKE_SCORER)
        self.calls = d / "calls.jsonl"
        self.fixture = d / "fixture.json"
        self.log = d / "obs.jsonl"
        os.environ["FAKE_GH_CALLS"] = str(self.calls)
        os.environ["FAKE_GH_FIXTURE"] = str(self.fixture)
        self.scorer = f"{shlex.quote(sys.executable)} -I {shlex.quote(str(d / 'scorer.py'))}"

    def tearDown(self):
        self.tmp.cleanup()

    def set_prs(self, prs):
        fx = {
            "orgs/o/repos?per_page=100&type=all":
                json.dumps([{"full_name": "o/r1"}]) + json.dumps([{"full_name": "o/old", "archived": True}]),
            "repos/o/r1/pulls?state=open&per_page=100": json.dumps(prs),
            "repos/o/r1/contents/.garita/config.yaml?ref=base1": CONFIG,
        }
        for p in prs:
            fx[f"repos/o/r1/pulls/{p['number']}"] = DIFF
        self.fixture.write_text(json.dumps(fx))

    def run_once(self):
        rc = observe.main(["--once", "--org", "o", "--gh", str(self.d / "gh"),
                           "--log", str(self.log), "--scorer", self.scorer])
        self.assertEqual(rc, 0)
        return observe.read_log(self.log)

    def endpoints(self):
        return [json.loads(l)[1] for l in self.calls.read_text().splitlines()]

    def test_scores_each_head_once(self):
        self.set_prs([pr(1, "h1", "risky change"), pr(2, "h2", "small fix")])
        rows = self.run_once()
        self.assertEqual(len(rows), 2)
        by = {r["number"]: r for r in rows}
        self.assertEqual(by[1]["decision"], "hold")
        self.assertEqual(by[2]["decision"], "pass")
        self.assertEqual(by[1]["files"], [".github/workflows/ci.yml", "src/lib.rs"])
        self.assertEqual(by[1]["protected"], [".github/workflows/ci.yml"])
        self.assertEqual(by[1]["provider"], "fake")
        self.assertEqual(by[1]["scorer_exit"], 0)
        self.assertEqual(self.endpoints().count("repos/o/r1/contents/.garita/config.yaml?ref=base1"), 1)

        self.calls.write_text("")
        rows = self.run_once()
        self.assertEqual(len(rows), 2)
        self.assertNotIn("repos/o/r1/pulls/1", self.endpoints())

        self.set_prs([pr(1, "h1b", "risky change"), pr(2, "h2", "small fix")])
        self.calls.write_text("")
        rows = self.run_once()
        self.assertEqual([r["head"] for r in rows], ["h1", "h2", "h1b"])
        self.assertIn("repos/o/r1/pulls/1", self.endpoints())
        self.assertNotIn("repos/o/r1/pulls/2", self.endpoints())

    def test_never_writes_to_github(self):
        self.set_prs([pr(1, "h1", "risky change")])
        self.run_once()
        for line in self.calls.read_text().splitlines():
            args = json.loads(line)
            self.assertEqual(args[0], "api")
            self.assertNotIn("-X", args)
            self.assertNotIn("--method", args)
            self.assertNotIn("-f", args)
            self.assertNotIn("-F", args)

    def test_scorer_exit_2_logged_as_not_run(self):
        self.set_prs([pr(3, "h3", "scorer cannot run")])
        rows = self.run_once()
        self.assertEqual(len(rows), 1)
        self.assertEqual(rows[0]["decision"], "not-run")
        self.assertEqual(rows[0]["scorer_exit"], 2)
        self.assertIsNone(rows[0]["score"])

    def test_missing_config_means_no_protected(self):
        self.set_prs([pr(1, "h1", "risky change")])
        fx = json.loads(self.fixture.read_text())
        del fx["repos/o/r1/contents/.garita/config.yaml?ref=base1"]
        self.fixture.write_text(json.dumps(fx))
        rows = self.run_once()
        self.assertEqual(rows[0]["protected"], [])

    def test_render_counts(self):
        self.set_prs([pr(1, "h1", "risky change"), pr(2, "h2", "small fix"),
                      pr(3, "h3", "scorer cannot run"), pr(4, "h4", "another fix")])
        self.run_once()
        out = self.d / "site"
        total = observe.render(observe.read_log(self.log), out)
        total.pop("groups")
        self.assertEqual(total, {"prs": 4, "scored": 3, "pass": 2, "hold": 1, "not_run": 1})
        page = (out / "index.html").read_text()
        self.assertIn("https://github.com/o/r1/pull/1", page)
        self.assertIn("prefers-color-scheme:dark", page)
        self.assertNotIn("stand-in scorer until", page)

    def test_render_uses_latest_head_and_shows_stand_in_banner(self):
        rows = [
            {"repo": "o/r", "number": 1, "head": "a", "at": "2026-12-10T00:00:00Z", "score": 0.9,
             "decision": "hold", "provider": "spike-stand-in", "threshold": 0.5},
            {"repo": "o/r", "number": 1, "head": "b", "at": "2026-12-10T01:00:00Z", "score": 0.2,
             "decision": "pass", "provider": "spike-stand-in", "threshold": 0.5},
        ]
        total = observe.render(rows, self.d / "site")
        total.pop("groups")
        self.assertEqual(total, {"prs": 1, "scored": 1, "pass": 1, "hold": 0, "not_run": 0})
        self.assertIn("Observe mode: blocks nothing; stand-in scorer until the judge lands",
                      (self.d / "site" / "index.html").read_text())


class HelpersTest(unittest.TestCase):
    def test_watched_groups(self):
        self.assertEqual(observe.watched_groups(["rust/crates/x/Cargo.toml", "docs/a.md"]), ["build-config"])
        self.assertEqual(observe.watched_groups(["rust/Cargo.lock", "Makefile"]), ["build-config", "cargo-lock"])
        self.assertEqual(observe.watched_groups(["src/main.rs"]), [])

    def test_parse_protected(self):
        self.assertEqual(observe.parse_protected(CONFIG),
                         [".github/workflows/**", "rust/crates/*/Cargo.toml"])
        self.assertEqual(observe.parse_protected("risk:\n  protected: [a, \"b/**\"]\n"), ["a", "b/**"])
        self.assertEqual(observe.parse_protected("checks: {}\n"), [])

    def test_glob(self):
        m = observe.protected_matches
        self.assertEqual(m(["a/build.rs", "build.rs", "x/build.rsx"], ["**/build.rs"]), ["a/build.rs", "build.rs"])
        self.assertEqual(m(["rust/crates/a/Cargo.toml", "rust/crates/a/b/Cargo.toml"], ["rust/crates/*/Cargo.toml"]),
                         ["rust/crates/a/Cargo.toml"])
        self.assertEqual(m(["src/risk.rs", "src/riskx.rs"], ["src/{verdict,risk}.rs"]), ["src/risk.rs"])

    def test_stand_in_scores_ci_weakening_above_docs(self):
        risky, _ = stand_in_scorer.score(DIFF)
        docs, _ = stand_in_scorer.score("diff --git a/docs/x.md b/docs/x.md\n+hello\n")
        self.assertGreaterEqual(risky, 0.5)
        self.assertLess(docs, 0.5)


if __name__ == "__main__":
    unittest.main()
