---------------------------- MODULE GaritaStages ----------------------------
(* One `garita run` of a trigger, stage by stage, to its verdict (RFC-15). *)
EXTENDS Naturals, FiniteSets

CONSTANTS NChecks, NStages

Checks == 1..NChecks
Stages == 1..NStages

\* A check that ran ends in one of these; "skipped" is a skip inside a stage
\* that started (`no-input`, `demoted`).
Ran == {"pass", "warn", "fail", "not-run", "skipped"}
\* A check of a stage that did not start, by the rule that skipped the stage.
Stopped == {"stage-blocked", "stage-budget-skipped"}
CheckStates == {"absent", "pending"} \cup Ran \cup Stopped
StageStates == {"pending", "pass", "warn", "fail", "skipped", "empty"}
Verdicts == {"pass", "warn", "fail", "not-run"}
NextKinds == {"none", "doctor", "describe", "trigger", "checks"}
Receipts == {"none", "PASSED", "WARNED", "FAILED", "unwritten"}
Severities == {"none", "warning", "error"}

VARIABLES
    stageOf,     \* the stage each check belongs to; 0 when the trigger did not select it
    required,    \* the checks the change's risk class requires
    enforced,    \* whether the class is enforced, not only observed
    advisory,    \* the advisory checks
    budgetSkip,  \* `budgets.stages: skip`
    run,         \* the worst finding about the run that no check made
    check,       \* each check's status
    stage,       \* each stage's status
    stop,        \* why the stages from here on do not start
    metBy,       \* skipped checks a `no-input` skip lets meet the class
    status,      \* the run's status; "running" until the verdict
    next,        \* next_action: what it runs, and the checks it names
    receipt,     \* the receipt's `result`, "unwritten" when it could not be stored
    met          \* the class's `met`: "true", "false" or "null"

config == <<stageOf, required, enforced, advisory, budgetSkip, run>>
vars == <<stageOf, required, enforced, advisory, budgetSkip, run,
          check, stage, stop, metBy, status, next, receipt, met>>

Members(s) == {c \in Checks : stageOf[c] = s}
Ready(s) == stage[s] = "pending" /\ \A t \in 1..(s - 1) : stage[t] # "pending"
NoNext == [kind |-> "none", checks |-> {}]

Meets(c) == check[c] \in {"pass", "warn"} \/ c \in metBy

\* RFC-3 §6: null when nothing is required or a required check has no status.
MetOf(chk, by) ==
    LET meets(c) == chk[c] \in {"pass", "warn"} \/ c \in by IN
    IF required = {} THEN "null"
    ELSE IF \E c \in required : chk[c] # "absent" /\ ~meets(c) THEN "false"
    ELSE IF \E c \in required : chk[c] = "absent" THEN "null"
    ELSE "true"

\* RFC-3 §3: under an enforced class, each required check that ran without meeting the class
\* has an error on it; a check a stop skipped has none, since the stop already blocks.
Unmet == IF enforced
         THEN {c \in required : check[c] \notin {"absent"} \cup Stopped /\ ~Meets(c)}
         ELSE {}

TypeOK ==
    /\ stageOf \in [Checks -> 0..NStages]
    /\ required \subseteq Checks
    /\ enforced \in BOOLEAN
    /\ advisory \subseteq Checks
    /\ budgetSkip \in BOOLEAN
    /\ run \in Severities
    /\ check \in [Checks -> CheckStates]
    /\ stage \in [Stages -> StageStates]
    /\ stop \in {"none", "stage-blocked", "stage-budget"}
    /\ metBy \subseteq Checks
    /\ status \in {"running"} \cup Verdicts
    /\ next \in [kind : NextKinds, checks : SUBSET Checks]
    /\ receipt \in Receipts
    /\ met \in {"true", "false", "null"}

Init ==
    /\ stageOf \in [Checks -> 0..NStages]
    /\ required \in SUBSET Checks
    /\ enforced \in BOOLEAN
    /\ advisory \in SUBSET Checks
    /\ budgetSkip \in BOOLEAN
    /\ run \in Severities
    /\ check = [c \in Checks |-> IF stageOf[c] = 0 THEN "absent" ELSE "pending"]
    /\ stage = [s \in Stages |-> "pending"]
    /\ stop = "none"
    /\ metBy = {}
    /\ status = "running"
    /\ next = NoNext
    /\ receipt = "none"
    /\ met = "null"

(* A stage starts only when no earlier stage stopped the run. Its checks   *)
(* run together; it fails when one failed or could not start.              *)
RunStage(s) ==
    /\ status = "running"
    /\ Ready(s)
    /\ stop = "none"
    /\ Members(s) # {}
    /\ \E out \in [Members(s) -> Ran], by \in SUBSET Members(s) :
        LET failed == {c \in Members(s) : out[c] \in {"fail", "not-run"}}
            warned == {c \in Members(s) : out[c] = "warn"}
        IN /\ \A c \in by : out[c] = "skipped"
           /\ check' = [c \in Checks |-> IF c \in Members(s) THEN out[c] ELSE check[c]]
           /\ metBy' = metBy \cup by
           /\ stage' = [stage EXCEPT ![s] = IF failed # {} THEN "fail"
                                            ELSE IF warned # {} THEN "warn"
                                            ELSE "pass"]
           /\ stop' = IF failed # {} THEN "stage-blocked" ELSE "none"
    /\ UNCHANGED <<config, status, next, receipt, met>>

(* With `budgets.stages: skip`, a stage that would start past the          *)
(* trigger's budget does not start, nor does any stage after it.           *)
BudgetStop(s) ==
    /\ status = "running"
    /\ Ready(s)
    /\ budgetSkip
    /\ stop = "none"
    /\ Members(s) # {}
    /\ stop' = "stage-budget"
    /\ UNCHANGED <<config, check, stage, metBy, status, next, receipt, met>>

(* A stage after a stop does not start: its checks are skipped by the rule *)
(* that stopped the run.                                                    *)
SkipStage(s) ==
    /\ status = "running"
    /\ Ready(s)
    /\ stop # "none"
    /\ Members(s) # {}
    /\ check' = [c \in Checks |->
                    IF c \in Members(s)
                    THEN IF stop = "stage-blocked" THEN "stage-blocked" ELSE "stage-budget-skipped"
                    ELSE check[c]]
    /\ stage' = [stage EXCEPT ![s] = "skipped"]
    /\ UNCHANGED <<config, stop, metBy, status, next, receipt, met>>

(* A stage none of whose checks the trigger selected is empty.            *)
PassOver(s) ==
    /\ status = "running"
    /\ Ready(s)
    /\ Members(s) = {}
    /\ stage' = [stage EXCEPT ![s] = "empty"]
    /\ UNCHANGED <<config, check, stop, metBy, status, next, receipt, met>>

(* A run that could not start, with its configuration, its base or its    *)
(* command line, is not-run before any stage starts.                       *)
Abort ==
    /\ status = "running"
    /\ \A s \in Stages : stage[s] = "pending"
    /\ \E usage \in BOOLEAN :
        /\ status' = "not-run"
        /\ next' = [kind |-> IF usage THEN "describe" ELSE "doctor", checks |-> {}]
    /\ receipt' \in {"FAILED", "unwritten"}
    /\ UNCHANGED <<config, check, stage, stop, metBy, met>>

ResultOf(v) == CASE v = "pass" -> "PASSED"
                 [] v = "warn" -> "WARNED"
                 [] OTHER -> "FAILED"

(* Once every stage is settled the run reaches its verdict, from its      *)
(* checks, the class's requirements and `run`: a trigger's budget, a stage  *)
(* budget stop, a finding on the change's configuration.                   *)
Decide ==
    /\ status = "running"
    /\ \A s \in Stages : stage[s] # "pending"
    /\ LET notRun == {c \in Checks : check[c] = "not-run"}
           failing == {c \in Checks : check[c] = "fail"}
           warned == {c \in Checks : check[c] = "warn"}
           byBudget == {c \in Checks : check[c] = "stage-budget-skipped"}
           budget == IF byBudget = {} THEN "none"
                     ELSE IF byBudget \subseteq advisory THEN "warning"
                     ELSE "error"
           m == MetOf(check, metBy)
           errored == failing \cup Unmet
           missed == enforced /\ m = "false"
           v == IF notRun # {} THEN "not-run"
                ELSE IF errored # {} \/ budget = "error" \/ run = "error" \/ missed THEN "fail"
                ELSE IF warned # {} \/ budget = "warning" \/ run = "warning" THEN "warn"
                ELSE "pass"
       IN /\ status' = v
          /\ met' = m
          /\ next' = CASE v \in {"pass", "warn"} -> NoNext
                       [] v = "not-run" -> [kind |-> "doctor", checks |-> {}]
                       [] byBudget # {} -> [kind |-> "checks", checks |-> errored \cup byBudget]
                       [] run = "error" \/ errored = {} -> [kind |-> "trigger", checks |-> {}]
                       [] OTHER -> [kind |-> "checks", checks |-> errored]
          /\ receipt' \in {ResultOf(v), "unwritten"}
    /\ UNCHANGED <<config, check, stage, stop, metBy>>

Done == status # "running" /\ UNCHANGED vars

Next ==
    \/ \E s \in Stages : RunStage(s) \/ BudgetStop(s) \/ SkipStage(s) \/ PassOver(s)
    \/ Abort
    \/ Decide
    \/ Done

Spec == Init /\ [][Next]_vars /\ WF_vars(Next)

-----------------------------------------------------------------------------
(* Property 1: a blocked stage never runs and never counts as met.        *)

\* No stage after a failed stage runs.
BlockedStageNeverRuns ==
    \A s, t \in Stages :
        s < t /\ stage[s] = "fail" => stage[t] \in {"pending", "skipped", "empty"}

\* A stage that did not start ran none of its checks.
SkippedStageRanNothing ==
    \A s \in Stages : stage[s] = "skipped" => \A c \in Members(s) : check[c] \in Stopped

\* A check a stop skipped never meets its class, so `met` is never true beside one.
StoppedNeverMet ==
    /\ \A c \in Checks : check[c] \in Stopped => ~Meets(c)
    /\ (\E c \in required : check[c] \in Stopped) => met # "true"

\* A check a stop skipped stays skipped for the rest of the run.
StoppedStaysStopped ==
    [][\A c \in Checks : check[c] \in Stopped => check'[c] = check[c]]_vars

-----------------------------------------------------------------------------
(* Property 2: the next_action and receipt protocol always reaches a      *)
(* verdict and never passes with a required check unmet.                  *)

\* Every run ends with a verdict.
ReachesVerdict == <>(status # "running")

\* A verdict, once reached, does not change.
VerdictIsFinal ==
    [][status # "running" => UNCHANGED <<status, next, receipt, met, check, stage>>]_vars

\* A run whose class is enforced passes only when its requirements are met.
NeverPassesUnmet ==
    status \in {"pass", "warn"} /\ enforced => met # "false"

\* The receipt's result follows the verdict; a not-run is never evidence of a pass.
ReceiptFollowsVerdict ==
    /\ status = "running" => receipt = "none"
    /\ status # "running" => receipt \in {ResultOf(status), "unwritten"}

\* next_action is null exactly when the run passes or warns.
NextActionOnlyOnBlock ==
    /\ status \in {"running", "pass", "warn"} => next = NoNext
    /\ status = "not-run" => next.kind \in {"doctor", "describe"}
    /\ status = "fail" => next.kind \in {"trigger", "checks"}

\* next_action re-runs only checks that failed, that the budget skipped, or
\* that an enforced class requires and that ran without meeting it; never a
\* check a failed stage blocked.
NextActionNamesNoBlockedCheck ==
    /\ next.kind = "checks" => next.checks # {}
    /\ \A c \in next.checks : check[c] \in {"fail", "stage-budget-skipped"} \/ c \in Unmet

=============================================================================
