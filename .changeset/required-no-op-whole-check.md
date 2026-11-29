---
default: patch
---

One empty partition no longer fails a required check that examined something.

A required, enforced check whose partitions, batches or turbo tasks examined files in at least one unit keeps each empty unit's zero-exit `no-op` finding at `warning`, and its class requirement reads the check's own status. Only when the check's `examined`, summed across its units, is 0 do its zero-exit `no-op` findings become errors and the requirement fail, enforced or observed. A no-op that exited non-zero stays an error, and a check the class does not require keeps its warning.
