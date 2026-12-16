---
paths:
  - ".github/**"
---

# GitHub workflows and repository files

- Every action is pinned to a full commit SHA with the version in a trailing comment (`uses: owner/action@<sha> # vX.Y.Z`). The repository refuses unpinned actions. Dependabot keeps the pins current; its minor and patch updates merge themselves once CI is green (`dependabot-automerge.yml`).
- The workflow default is `permissions: contents: read` (or `{}`), and each job declares its own. Only the release `sign` job gets an OIDC token and attestation rights. Three jobs can write repository contents: `publish` (the release), `automerge` (arming auto-merge on Dependabot updates) and the `weekly-release` job (release branch, tag, starting CI and Release); the last two run no action, only `gh` and `git`. The one stored secret is the deploy key of the `weekly-release` environment, which pushes the release tag.
- Checkouts use `persist-credentials: false`. Every job has `timeout-minutes`.
- CI runs on `pull_request`, never `pull_request_target`, and references no secrets, so fork pull requests run with a read-only token.
- Never interpolate `${{ github.event.* }}` or another attacker-controlled value directly into a `run:` script; pass it through `env:`.
- The release workflow uses no caches, so nothing written by a pull request run can reach a release. Tools are installed at exact versions.
- Workflows call the scripts in `scripts/` instead of repeating their logic, so the same check runs locally and in CI.
