# Open items

Open items are [GitHub issues](https://github.com/elpapimango/retroclawd/issues), one each, since 2026-12-18. Label: the machine family or `general`; `new emulator`, `debug`, `bug`, `enhancement`, `speed`,
`blocked` (a fact or an oracle is missing), `parked` (on hold or deferred until the owner says go, with the reason in the issue). `arcade` is for arcade hardware only.
There is no `backlog` label: the open issues are the backlog.
What is being worked on is shown by the issue's GitHub status, not a label: set it to `In progress` when work starts and `In review` when its pull request is open; back to `Backlog` if the work stops with the issue still open.

- **Close open items before adding features** (owner). A new idea becomes an issue.
- Every issue has a type (Feature, Bug or Task) and a parent: a specific one where it fits (#278 arcade boards, #183 debugging dumps), else the family's "all issues" issue (#289-#299). Link "blocked by" where one issue has to come first.
- A pull request that closes an item says `Closes #N`.
- The speed list from the profiles of 2026-12-12 is in issue #154; how to profile is there too.
- The old list and its history: `git log -p -- TODO.md`. The per-family `TODO.md` files under `machines/` are history too.
