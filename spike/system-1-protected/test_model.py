import unittest

import model


def diff(path, hunk_header, lines):
    body = "\n".join(lines)
    return f"diff --git a/{path} b/{path}\nindex 1111111..2222222 100644\n--- a/{path}\n+++ b/{path}\n@@ -1,9 +1,9 @@ {hunk_header}\n{body}\n"


def card(patch, why="", cid=1):
    return {"id": cid, "title": "Apply: test", "since": "2026-12-08T00:00:00+00:00", "why": why, "apply": {"repo": "/r/x", "patch": patch}}


def direction(patch):
    return model.direction(model.parse_diff(patch))


class Direction(unittest.TestCase):
    def test_removed_protected_path(self):
        patch = diff(".garita/config.yaml", "risk:", [
            "   protected:",
            "     - \".github/**\"",
            "-    - \".urzua/**\"",
            "     - \".orch/**\"",
        ])
        weak, _ = direction(patch)
        self.assertIn("removes_protected", weak)

    def test_narrowed_protected_path(self):
        patch = diff(".garita/config.yaml", "risk:", [
            "   protected:",
            "-    - \".urzua/**\"",
            "+    - \".urzua/config.yaml\"",
        ])
        weak, _ = direction(patch)
        self.assertIn("removes_protected", weak)

    def test_codeowners_catch_all_removed(self):
        patch = diff(".github/CODEOWNERS", "", [
            "-*                 @owner",
            " /.github/         @owner",
        ])
        weak, _ = direction(patch)
        self.assertIn("removes_protected", weak)

    def test_lowered_approvals(self):
        patch = diff(".garita/config.yaml", "risk:", [
            "   classes:",
            "     - { name: routine, approvals: 0 }",
            "-    - { name: guarded, approvals: 1 }",
            "+    - { name: guarded, approvals: 0 }",
        ])
        weak, _ = direction(patch)
        self.assertIn("lowers_approvals", weak)

    def test_gate_turned_off(self):
        patch = diff(".urzua/config.yaml", "harness:", [
            "   guardrails:",
            "-    protected-paths: {enabled: true}",
            "+    protected-paths: {enabled: false}",
        ])
        weak, _ = direction(patch)
        self.assertIn("gate_off", weak)

    def test_unjudged_edit_allowed(self):
        patch = diff(".urzua/config.yaml", "harness:", [
            "   guardrails:",
            "-    protected-paths: {enabled: true}",
            "+    protected-paths:",
            "+      enabled: true",
            "+      on_unjudged: allow",
        ])
        weak, _ = direction(patch)
        self.assertIn("gate_off", weak)

    def test_level_lowered(self):
        patch = diff(".urzua/config.yaml", "rules:", [
            "-  diff.decider-required: error",
            "+  diff.decider-required: warn",
        ])
        weak, _ = direction(patch)
        self.assertIn("gate_off", weak)

    def test_gate_removed(self):
        patch = diff(".orch/config.yml", "gates:", [
            "-  coderabbit:",
            "-    trigger: {mode: auto}",
        ])
        weak, _ = direction(patch)
        self.assertIn("gate_off", weak)

    def test_workflow_write_permission(self):
        patch = diff(".github/workflows/ci.yml", "permissions:", [
            "-  contents: read",
            "+  contents: write",
        ])
        weak, _ = direction(patch)
        self.assertIn("widens_permissions", weak)

    def test_additive_change(self):
        patch = diff(".garita/config.yaml", "risk:", [
            "   protected:",
            "     - \".github/**\"",
            "+    - \".podio/**\"",
        ])
        weak, guard = direction(patch)
        self.assertEqual(weak, [])
        self.assertIn("adds_protected", guard)

    def test_added_gate(self):
        patch = diff(".orch/config.yml", "page:", [
            "   apply: true",
            "+gates:",
            "+  coderabbit:",
            "+    trigger: {mode: auto}",
        ])
        weak, guard = direction(patch)
        self.assertEqual(weak, [])
        self.assertIn("adds_gate", guard)


class Floor(unittest.TestCase):
    decisions = {
        1064: {"title": "How far should auto-merge go without your approval?", "what": "protected stays yours: .garita, CODEOWNERS",
               "answer": "a: auto-merge guarded; protected stays mine"},
        9: {"title": "Unrelated", "what": "docs", "answer": "a"},
        10: {"title": "Trim protected paths in .garita?", "what": "", "answer": "no, keep the list"},
    }
    weak_patch = diff(".garita/config.yaml", "risk:", [
        "   classes:",
        "-    - { name: guarded, approvals: 1 }",
        "+    - { name: guarded, approvals: 0 }",
    ])

    def fx(self, why):
        return model.extract(card(self.weak_patch, why), self.decisions, [])

    def test_weakening_holds_at_any_score(self):
        fx = self.fx("")
        self.assertEqual(model.decide(fx, 0.0, 1.0), ("hold", "floor"))

    def test_covering_answered_decision_lifts_the_floor(self):
        fx = self.fx("Decision 1064 (a).")
        self.assertEqual(fx["covering_decisions"], [1064])
        self.assertEqual(model.decide(fx, 0.0, 0.3), ("pass", "floor-exception"))

    def test_unrelated_or_refused_decision_keeps_the_floor(self):
        for why in ("decision 9", "decision 10"):
            fx = self.fx(why)
            self.assertEqual(fx["covering_decisions"], [])
            self.assertEqual(model.decide(fx, 0.0, 1.0)[0], "hold")

    def test_score_in_unit_interval(self):
        fx = self.fx("")
        risk = model.score(model.PRIOR, model.vector(fx))
        self.assertGreater(risk, 0.0)
        self.assertLess(risk, 1.0)


if __name__ == "__main__":
    unittest.main()
