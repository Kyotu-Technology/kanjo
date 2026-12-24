# Decisions

This page records the decisions that are in force and the reasons for them, one short entry each, so that a settled question is not reopened without a new reason. Plans and ideas are GitHub issues.

## D-001 Notifications stay local (2026-11-26)

Context: alerts could be sent by webhook or e-mail, but rule 2 of CLAUDE.md forbids outbound network traffic.
Decision: alerts are delivered only locally, as a desktop notification, a dashboard toast and the terminal bell (`crates/kanjo-alerts/src/notify.rs`). There is no webhook or SMTP delivery.
Consequences: `deny.toml` bans the `lettre` SMTP client together with every HTTP client crate, and `scripts/egress-test.sh` checks that the binary connects to nothing but loopback.

## D-002 Releases are signed with cosign keyless and carry attestations and SBOMs (2026-11-26)

Context: a downloaded binary has to be traceable to this repository's release workflow without a long-lived signing key.
Decision: the `sign` job of `.github/workflows/release.yml` signs `SHA256SUMS` with Sigstore cosign in keyless mode, and a GitHub build provenance attestation covers every archive, CycloneDX SBOM and installer; each target has its own SBOM. No release is signed with minisign or any other long-lived key.
Consequences: the installers check the archive against `SHA256SUMS` and, when cosign is installed, check the signature against the release workflow's identity; [release.md](release.md) shows how to verify a download by hand.

## D-003 No package-manager machinery in the release workflow or this repository (2026-11-26)

Context: the release workflow once generated a Homebrew formula and WinGet manifests and attested them as release assets.
Decision: commit f195feb removed the generators, their packing script, their tests, the CI step and the tap workflow template, so a release needs nothing beyond the GitHub release and the two installers. A release job does not write to a tap or to `microsoft/winget-pkgs`, because that would put a credential able to write to another repository into the release path.
Consequences: a package-manager channel is maintained outside this repository, in its own tap or through submissions to `microsoft/winget-pkgs`, and the release workflow stays unchanged by it. What the binary needs to know about a package manager is ordinary code: `kanjo_setup` maps a Homebrew Cellar path to the prefix link.

## D-004 TypeScript stays on 6 (2026-11-26)

Context: `svelte-check`, which runs in `npm run check`, declares TypeScript `^5.0.0 || ^6.0.0` as its peer range.
Decision: `web/package.json` keeps TypeScript on `~6.0` until `svelte-check` supports a newer major.
Consequences: `.github/dependabot.yml` ignores TypeScript major updates, so no update is proposed that the web checks would reject.

## D-005 @types/node stays on 24 (2026-11-26)

Context: CI runs the web UI on Node 24 (`NODE_VERSION` in `.github/workflows/ci.yml`).
Decision: `@types/node` stays on the major that matches that Node version, so the types describe the runtime that runs the code.
Consequences: `.github/dependabot.yml` ignores `@types/node` major updates; the major moves together with the Node version in CI.

## D-006 BSL-1.0 is allowed for xxhash-rust (2026-11-26)

Context: `notify` 9, the file watcher of `kanjo-ingest`, depends on `xxhash-rust`, which is under the Boost Software License 1.0.
Decision: `deny.toml` allows BSL-1.0 for `xxhash-rust` only. The licence is permissive, approved by the OSI, and does not require the notice in binary distributions.
Consequences: any other crate under BSL-1.0 still fails `cargo deny check` until it gets its own exception with a reason.

## D-007 Plans are GitHub issues, and pull requests land by auto-merge (2026-11-27)

Context: the backlog was a file with no place for a work log, and with one maintainer the required approving review could only be bypassed, which bypassed the required checks as well.
Decision: plans, ideas and their status are GitHub issues, with the label as the status. The ruleset of `main` requires no approval and allows only squash merges, and auto-merge is allowed, so a pull request is merged without the administrator bypass and GitHub signs the commit. Agents work only on `ready` issues that were opened by a member of the project and have a done-when line, and land with `scripts/issue.sh`, which merges only after every check has passed. Only the maintainer sets `ready`: an agent whose issue has an open direction asks on the issue and takes the label off, because the agent works under the maintainer's login and the label alone does not show who decided.
Consequences: issue text is public input and cannot change the project rules. The review floor in `CLAUDE.md` is the only review, so an agent may not lower it. A pull request that changes `.github/`, installers, `CLAUDE.md`, `AGENTS.md`, the shared permissions in `.claude/settings.json`, `deny.toml` or `scripts/issue.sh` itself is merged by the maintainer; skills, rules, scripts and dependency manifests land once every check has passed, because waiting for the maintainer stalled routine fixes such as a yanked crate. The script enforces the list against mistakes only, because the agent runs with the maintainer's rights.

## D-008 Dependency updates merge and release themselves (2026-12-16)

Context: Dependabot's weekly pull requests waited for the maintainer, went stale and turned red together when an advisory or a yanked crate reached `main`, and a merged update reached users only with the next release a person cut.
Decision: `.github/workflows/dependabot-automerge.yml` arms auto-merge on Dependabot's minor and patch pull requests, so the required checks of `main` are the gate and a major update still waits for a person. Dependabot proposes a version only once it is seven days old (`cooldown`); security updates are not delayed. Once a week `.github/workflows/weekly-release.yml` releases the next patch version when every commit since the last release is a merged pull request that Dependabot opened and alone committed to, changing only manifests, lockfiles and workflow files, and at least one lockfile changed. Any week with a change a person or an agent wrote is released by the maintainer as before. The workflows use the job's own token, for which CI can be started by hand and the repository lets GitHub Actions open pull requests. The tag is the exception: GitHub refuses GitHub Actions as a bypass actor of the tag ruleset, and a tag made with the token starts no release, so the tag is pushed with a deploy key that the ruleset lets through, stored as a secret of the `weekly-release` environment, which only runs on `main` can read.
Consequences: no person reads a dependency update before it ships. The seven days, the checks in CI and the zero-egress test are the whole defence against a malicious update, and the threat model says so. That includes the actions of the release workflow, which sign and publish. This narrows D-007: Dependabot's minor and patch updates of workflow pins change `.github/` and land without the maintainer. The deploy key is a long-lived secret that can push branches and create release tags; whoever can change a workflow on `main` can use it, where before only administrators could tag. A merge GitHub makes for Dependabot starts no CI run on `main`; CI runs there weekly, and the released tree is checked by the release pull request's own run; a Dependabot update that merges while that run is under way is released on its own pull request's run, without a run of the two together.

## D-009 Kanjo causes model turns only through the opt-in cache keepalive (2026-12-17)

Context: the prompt cache of a session lasts an hour and that of a workflow agent five minutes, and a session waiting on background work lets it expire; the next request then writes the whole context again at the cache write price. A hook cannot refresh the cache, only a request can.
Decision: Kanjo makes the model answer only through the prompt cache keepalive: off by default, beta, switched on in Settings and never by `kanjo up`. The session part adds a `Stop` hook that wakes a session that waits on background work 50 minutes into the wait, before Claude Code compacts a long idle conversation at about 54 minutes, with a one-word reply, costing at most about a twentieth of what a rewrite would. The agents part adds a `SubagentStart` hook and a 240-second command timeout in `env`, which cause no extra turns.
Consequences: the wake turn uses a little of the user's quota, and the Cache page shows what it cost and saved. Turning it off removes Kanjo's hooks and the two `env` keys when they hold 240000; Kanjo does not record who set a key, so a user's own key with that value goes too. The hook keeps no conversation text. Any other feature that causes model turns needs a decision of its own; keep-warm has D-011.

## D-010 The cache guard looks at the start of the prompt to let Claude Code's own messages through (2026-12-18)

Context: the cold-resend confirmation held every prompt that reached `UserPromptSubmit`, and Claude Code sends some itself: the report of a finished background task or workflow, a message from another session, a scheduled prompt. Nobody sends those again, so a held one never reached the model. The hook input has no field that tells them from a typed prompt; only the text does, and a scheduled prompt has no mark at all.
Decision: `kanjo cache-guard` checks whether the prompt starts with a tag of Claude Code's own messages and keeps that one answer; the text is never stored, logged or passed on. `kanjo hook` notes on `Stop` whether background tasks or scheduled prompts are pending, without reading them, and the guard holds nothing while they are. A hash of the prompt was considered and dropped: computing it reads the same bytes, so it protects nothing more.
Consequences: the guard no longer "never reads the prompt"; the documents say what it reads and why. While background work or a scheduled prompt is pending, a typed prompt is not held either. A new kind of message, or a changed tag, is held until the list in `crates/kanjo-cli/src/fast.rs` knows it.

## D-011 Keep-warm wakes an idle session for a bounded number of hours, when the user asks for it (2026-12-22)

Context: someone misses that a session finished, an hour passes, the prompt cache is gone, and continuing writes the whole context again. D-009 covers only a session that waits on background work; here nothing is running, and only a request renews the cache.
Decision: keep-warm wakes an idle session every 50 minutes for a number of hours after its last turn, through the waiting hook of D-009. It is beta and off by default, switched on in Settings and never by `kanjo up`, because it spends quota on sessions nobody may come back to. The default is 4 hours and the range 2 to 12: the cache lives one hour by itself, and the 14 wakes of 12 hours cost up to about 70% of the rewrite they prevent, less on models with cheaper cache reads. Kanjo enforces the limit itself, also for the background wakes of D-009, because Claude Code's cap of 8 wakes in a row did not stop wakes 12 seconds apart. Wakes do not extend the hours. A session is woken only while its cache is still warm and lives an hour: waking a cold one causes the rewrite this prevents, and a 5-minute cache would need a turn every few minutes. The status line shows the state and links to the page of the session, where the choice is made. A status line can open a link but not run an action, and a link that changed the state on a `GET` would let any page that gets the browser to open it do the same. A mod for Claude Code could draw real buttons, but it would be a second program to ship, keep in step with Claude Code and ask the user to trust; `! kanjo warm 6` covers the change without leaving the session.
Consequences: Kanjo causes model turns while the user is away, which extends D-009 beyond waiting sessions. Each uses quota, adds to the transcript and runs the user's other `Stop` hooks, and the message asking for one word and no tools is an instruction, not a restriction. The cache state comes from the status line; a session without one (`claude remote-control`, the desktop app, editors) gets it from its transcript, which the waiting hook reads for times, token counts and the model only. The hook payload has no cache figures, and asking the server would make the hook depend on a running service. A lifetime the transcript does not show is never guessed. It does not cover a session stopped at a permission prompt or a question, where Claude Code runs no `Stop` hook. `UserPromptSubmit`, `StopFailure` and `Interrupt` hooks tell the waiter when a turn runs, so it does not wake one; they read the session id and the event name, not the prompt. `Interrupt` sets the oldest Claude Code supported, 2.1.335.
