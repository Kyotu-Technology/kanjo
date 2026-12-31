#!/bin/sh
# Releases without a person: the week's dependency updates
# (.github/workflows/weekly-release.yml) and security updates
# (.github/workflows/security-release.yml).
#
#   scripts/weekly-release.sh plan              next version, or why none (exit 3)
#   scripts/weekly-release.sh prepare <x.y.z>   write version and changelog into the tree
#   scripts/weekly-release.sh run               plan, prepare, pull request, CI, merge, tag, Release
#   scripts/weekly-release.sh trial             the pull request and CI steps on a branch that is never merged
#   scripts/weekly-release.sh scan              vulnerable dependencies and their fixes, as key=value lines
#   scripts/weekly-release.sh fix               release the last release plus the fixes, then update main
#
# plan names a version only when every commit on main since the last release
# tag is a merged pull request that Dependabot or a workflow of this repository
# opened and alone committed to (a merge of main into its branch aside), the
# commits change nothing but dependency manifests, lockfiles, workflow files
# and the changelog, and at least one lockfile changed. Anything else is left
# to the maintainer.
#
# scan reads the last release tag and origin/main as last fetched, and changes
# neither. It needs cargo-audit, jq, npm and gh. fix takes what scan printed
# from the environment: LAST, RELEASE_STEPS, MAIN_STEPS, NPM and ADVISORIES;
# with TRIAL=true it stops before the tag and leaves main alone. A step that is
# already in place is skipped, so a run that stopped half way can be repeated.
#
# run, trial and fix need gh with a token that may write contents and pull
# requests (fix also actions), and TAG_REMOTE, a remote that may create release
# tags and whose pushes start workflows.
set -euf

API='repos/{owner}/{repo}'

die() {
	echo "weekly-release.sh: $*" >&2
	exit 1
}

skip() {
	echo "weekly-release.sh: no release: $*" >&2
	exit 3
}

# Whether version $1 is lower than version $2.
lower() {
	[ "$1" != "$2" ] && [ "$(printf '%s\n%s\n' "$1" "$2" | sort -V | head -n 1)" = "$1" ]
}

workspace_version() {
	sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' "${1:-Cargo.toml}"
}

# Exits 3 with the reason unless $1..$2 holds only updates made by Dependabot
# and by the workflows of this repository.
only_updates() {
	commits=$(git rev-list "$1..$2") || die "cannot list $1..$2"
	[ -n "$commits" ] || skip "nothing merged since $1"
	for c in $commits; do
		prs=$(gh api "$API/commits/$c/pulls" --jq '[.[] | select(.merged_at != null) | "\(.number) \(.user.login)"] | join(",")') || die "cannot read the pull request of $c"
		case $prs in *,* | "") skip "$c is not one merged pull request" ;; esac
		opener=${prs#* }
		case $opener in "dependabot[bot]" | "github-actions[bot]") ;; *) skip "$c is not a merged pull request of Dependabot or a workflow" ;; esac
		authors=$(gh api "$API/pulls/${prs%% *}/commits" --paginate --jq '.[] | select(.parents | length < 2) | .author.login // "unknown"') || die "cannot read the commits of #${prs%% *}"
		authors=$(printf '%s\n' "$authors" | sort -u | tr '\n' ' ')
		[ "$authors" = "$opener " ] || skip "#${prs%% *} has commits by $authors"
	done
	files=$(git diff --name-only "$1" "$2") || die "cannot compare $1 and $2"
	other=$(printf '%s\n' "$files" | grep -Ev '^(CHANGELOG\.md|Cargo\.lock|Cargo\.toml|crates/[^/]+/Cargo\.toml|web/package\.json|web/package-lock\.json|\.github/workflows/[^/]+\.yml)$' || true)
	[ -z "$other" ] || skip "changes outside manifests, lockfiles, workflows and the changelog: $(printf '%s' "$other" | tr '\n' ' ')"
	printf '%s\n' "$files" | grep -Eq '^(Cargo\.lock|web/package-lock\.json)$' || skip "no lockfile changed, so the binary is the same"
}

# The highest release tag. A security release is tagged off main, so git
# describe on main would miss it.
last_release() {
	tag=$(git tag --list 'v*' | grep -Ex 'v[0-9]+\.[0-9]+\.[0-9]+' | sort -V | tail -n 1)
	[ -n "$tag" ] || die "no release tag"
	echo "$tag"
}

next_patch() {
	case $1 in
	*[!0-9.]* | *.*.*.* | .* | *. | *..*) die "cannot read the version $1" ;;
	*.*.*) echo "${1%.*}.$((${1##*.} + 1))" ;;
	*) die "cannot read the version $1" ;;
	esac
}

plan() {
	last=$(last_release)
	current=$(workspace_version)
	# Not a skip: a version without its tag is a release that stopped half way.
	[ "v$current" = "$last" ] || die "the workspace version $current is not the last release $last"
	only_updates "$last" origin/main
	next_patch "$current"
}

replace() {
	sed "$2" "$1" >"$1.tmp"
	mv "$1.tmp" "$1"
}

set_version() {
	new=$1
	old=$(workspace_version)
	[ -n "$old" ] || die "no version in [workspace.package]"
	old_re=$(printf '%s' "$old" | sed 's/\./\\./g')
	replace Cargo.toml "/^\[workspace.package\]/,/^\[/s/^version = \"$old_re\"/version = \"$new\"/"
	set +f
	for f in crates/*/Cargo.toml; do
		replace "$f" "s/^\(kanjo-[a-z]* = { version = \)\"$old_re\"/\1\"$new\"/"
	done
	set -f
	cargo update --workspace --quiet
}

prepare() {
	[ $# -eq 1 ] || die "prepare needs a version"
	awk '/^## \[Unreleased\]/ { on = 1; next } on && /^## / { exit } on && NF { bad = 1 } END { exit bad }' CHANGELOG.md ||
		die "CHANGELOG.md has entries under Unreleased; this release is the maintainer's"
	set_version "$1"
	insert_section "$(new_section "$new" Changed "Dependency updates only; Kanjo behaves as in $old.")"
}

new_section() {
	printf '## [%s] - %s\n\n### %s\n\n- %s\n' "$1" "$(date -u +%Y-%m-%d)" "$2" "$3"
}

# Puts the changelog section $1 above the newest release, below what is
# Unreleased.
insert_section() {
	SECTION=$1 awk '
		!done && /^## \[[0-9]/ { print ENVIRON["SECTION"] "\n"; done = 1 }
		{ print }
		END { exit !done }' CHANGELOG.md >CHANGELOG.md.tmp || die "CHANGELOG.md has no release to put a section above"
	mv CHANGELOG.md.tmp CHANGELOG.md
}

commit() {
	git -c user.name='github-actions[bot]' -c user.email='41898282+github-actions[bot]@users.noreply.github.com' \
		commit --quiet --all --message "$1"
}

# Enters a temporary worktree of $1. The next call or an exit removes it.
tree() {
	cleanup
	work=$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/kanjo-release.XXXXXX")
	trap cleanup EXIT
	trap 'exit 130' INT TERM
	git worktree add --quiet --detach "$work/tree" "$1"
	cd "$work/tree"
}

cleanup() {
	[ -n "$work" ] || return 0
	cd "$root"
	git worktree remove --force "$work/tree" || true
	rm -rf "$work"
	work=
}

# Needed after a merge too: GitHub keeps the branch when the workflow token merged.
drop_branch() {
	git push --quiet "$remote" --delete "$branch" || git push --quiet origin --delete "$branch" || true
}

# The exit trap from the push of $branch to $remote on.
withdraw() {
	[ -z "$pr" ] || gh pr close "$pr" || true
	drop_branch
	cleanup
}

# Commits the tree to $1 and opens the pull request titled $2. The push with the
# deploy key of TAG_REMOTE starts CI (ci.yml lists the branches): the run of a
# pull request opened with a workflow token waits for a person's approval, and
# GitHub does not count a run started by hand for a pull request. The ruleset of
# main wants signed commits, and GitHub signs one it creates itself for a
# workflow token; the push to origin, which starts nothing, gives it the tree.
# Sets pr. From the first push on, an exit closes the pull request and deletes
# the branch, until the caller clears the trap.
propose() {
	branch=$1
	remote=${TAG_REMOTE:?}
	pr=
	found=$(git ls-remote --heads "$remote" "$branch")
	[ -z "$found" ] || die "$branch exists on origin; an earlier run stopped half way"
	git checkout --quiet -b "$branch"
	commit "$2"
	git push --quiet origin "$branch"
	trap withdraw EXIT
	trap 'exit 130' INT TERM
	signed=$(gh api "$API/git/commits" -f message="$2" -f tree="$(git rev-parse 'HEAD^{tree}')" -f "parents[]=$(git rev-parse HEAD^)" --jq .sha)
	git fetch --quiet origin "$signed"
	git checkout --quiet -B "$branch" "$signed"
	git push --quiet --force "$remote" "$branch"
	url=$(gh pr create --base main --head "$1" --title "$2" --body "$3")
	pr=${url##*/}
}

run() {
	git fetch --quiet --tags origin main
	base=$(git rev-parse origin/main)
	[ "$(git rev-parse HEAD)" = "$base" ] || die "run from the head of main"
	version=$(plan) || {
		code=$?
		[ "$code" -eq 3 ] && exit 0
		exit "$code"
	}
	last=$(last_release)
	prepare "$version"
	propose "weekly/v$version" "Release $version: dependency updates" \
		"Opened by the Weekly release workflow: every commit since the last release is a dependency update by Dependabot or a workflow of this repository. It sets the version and the changelog section; the tag and the release follow the merge."
	scripts/issue.sh land "$pr"
	trap - EXIT
	drop_branch
	oid=$(gh pr view "$pr" --json mergeCommit --jq .mergeCommit.oid)
	parent=$(gh api "$API/commits/$oid" --jq '.parents[0].sha')
	# main may have moved while CI ran; whatever landed must pass the same test.
	# Then the tagged tree is the tested one plus updates that passed CI alone.
	git fetch --quiet origin main
	(only_updates "$last" "$parent") || die "main took something else during the release; $oid is not tagged, and tagging it is the maintainer's"
	# Pushed with the deploy key in TAG_REMOTE: the tag ruleset lets only
	# administrators and deploy keys create it, and a tag pushed with the
	# workflow token would not start the Release workflow.
	git push --quiet "${TAG_REMOTE:?}" "$oid:refs/tags/v$version"
	echo "v$version tagged at $oid; the Release workflow publishes it"
}

# Shows that a pull request opened with the workflow token can pass the required
# checks of main through the CI run its push starts. Merges and tags nothing.
trial() {
	git fetch --quiet --tags origin main
	set_version "$(next_patch "$(workspace_version)")"
	propose weekly/trial "Trial of the weekly release; closed unmerged" "Opened by scripts/weekly-release.sh trial. It is closed without a merge."
	tries=0
	# UNSTABLE is mergeable too: the pull request's own runs wait for approval.
	until state=$(gh pr view "$pr" --json mergeStateStatus --jq .mergeStateStatus) && { [ "$state" = CLEAN ] || [ "$state" = UNSTABLE ]; }; do
		tries=$((tries + 1))
		[ "$tries" -le 240 ] || {
			gh pr view "$pr" --json statusCheckRollup --jq '.statusCheckRollup[] | "\(.workflowName // "")/\(.name // .context) \(.status // .state) \(.conclusion // "")"'
			die "#$pr is $state after two hours"
		}
		sleep 30
	done
	echo "#$pr could be merged: every required check passed"
}

# The versions of crate $1 in Cargo.lock.
locked() {
	awk -v name="name = \"$1\"" '$0 == name { getline; gsub(/version = |"/, ""); print }' Cargo.lock
}

# One line per finding: name@version, the advisory or "yanked", the versions the
# advisory names as fixed.
# shellcheck disable=SC2016
FINDINGS='
(.vulnerabilities.list[] | "\(.package.name)@\(.package.version) \(.advisory.id) " + ([
	.versions.patched[] | split(",")[] | select(test("^ *(<|> *[0-9])") | not) | gsub("[^0-9A-Za-z.+-]"; "")
] | join(" "))),
((.warnings.yanked // [])[] | "\(.package.name)@\(.package.version) yanked")'

# Every crate of Cargo.lock as name@version.
crates() {
	awk '/^name = / { name = $3 } /^version = / && name { print name "@" $3; name = "" }' Cargo.lock | tr -d '"'
}

# cargo update that takes only versions at least a week old.
aged() {
	CARGO_REGISTRY_GLOBAL_MIN_PUBLISH_AGE='7 days' cargo update --quiet "$@" >&2
}

# Moves crate $1 to version $2, however new that is: an advisory names it. What
# moved along goes to a version a week old where one fits.
move() {
	before_move=$(crates)
	cargo update --quiet -p "$1" --precise "$2" >&2 || return
	# Again after a change: a crate can hold another one at a new version.
	until [ "${settled:-}" = "$(crates)" ]; do
		settled=$(crates)
		for moved in $(crates | grep -vxF -- "$before_move"); do
			# An advisory leaves out the part after "+".
			[ "${moved%%+*}" = "${1%@*}@${2%%+*}" ] || aged -p "$moved" || true
		done
	done
}

# Moves the yanked crate $1 to whatever its dependents take. Fails when it stays.
replace_yanked() {
	aged -p "$1" && ! locked "${1%@*}" | grep -qxF -- "${1#*@}"
}

# Moves the crates of the current tree that have an advisory or were yanked.
# Sets steps (name@old=new, for a yanked crate name@old~, in order), ids (the
# advisories the tree had) and left (the findings without a fix). An advisory's
# own version is asked for, not the newest: somebody has looked at it.
repair() {
	steps=
	# cargo-audit finds yanked crates only through the index cache this fills.
	cargo update --dry-run --quiet >&2
	while :; do
		report=$(scripts/cargo-audit.sh --json | grep '^{') || die "cargo audit gave no report"
		findings=$(printf '%s\n' "$report" | jq -r "$FINDINGS")
		[ -n "$steps" ] || ids=$(printf '%s\n' "$report" | jq -r '[.vulnerabilities.list[].advisory.id] | unique | join(" ")')
		[ -n "$findings" ] || break
		before=$steps
		while read -r crate id fixed; do
			name=${crate%@*}
			old=${crate#*@}
			locked "$name" | grep -qxF -- "$old" || continue
			if [ "$id" = yanked ]; then
				# Nobody has looked at the replacement: it has to be a week old.
				replace_yanked "$crate" && steps="$steps $crate~"
				continue
			fi
			for new in $(printf '%s\n' "$fixed" | tr ' ' '\n' | sort -V); do
				case $new in *.*.*) ;; *.*) new=$new.0 ;; *) new=$new.0.0 ;; esac
				lower "$old" "$new" || continue
				# Taken before: the fixed version is yanked and led back here.
				case "$steps " in *" $crate=$new "*) continue ;; esac
				if move "$crate" "$new"; then
					steps="$steps $crate=$new"
					break
				fi
			done
		done <<-EOF
			$findings
		EOF
		[ "$steps" != "$before" ] || break
	done
	left=$(printf '%s\n' "$findings" | awk 'NF { printf "%s%s %s", sep, $1, $2; sep = ", " }')
}

# The packages npm audit flags among svelte and what it depends on. The rest of
# web/ is build tooling and does not reach the binary.
svelte_flagged() {
	ui=$( (cd web && npm query '#svelte, #svelte *' --package-lock-only) | jq -ec 'map(.name) | select(. != [])') || die "npm query found no svelte"
	(cd web && npm audit --package-lock-only --json) |
		jq -er --argjson ui "$ui" '.vulnerabilities | keys | map(select(IN($ui[]))) | join(" ")' || die "npm audit gave no report"
}

report_unfixed() {
	unfixed="$unfixed${unfixed:+; }$1"
}

# Whether the release of tag $last is out. A tag without one may have been
# withheld: nothing is built on it.
published() {
	[ "$(gh release view "$last" --json isDraft --jq .isDraft)" = false ]
}

scan_release() {
	published || {
		report_unfixed "$last has no published GitHub release and was not audited"
		return
	}
	tree "$last"
	repair
	advisories=$ids
	flagged=$(svelte_flagged)
	if [ -n "$flagged" ]; then
		# Dependabot fixes main, and the release takes the packages from there.
		if [ -z "$main_flagged" ]; then npm=true; else report_unfixed "$last: npm audit flags $flagged, and on main $main_flagged"; fi
	fi
	[ -n "$advisories$npm" ] || return 0
	if [ -z "$left" ]; then
		release=$steps
	else
		report_unfixed "$last${steps:+ after$steps}: $left${npm:+, npm audit flags $flagged}"
		npm=
	fi
}

scan() {
	release='' main='' npm='' advisories='' sync='' unfixed=''
	last=$(last_release)

	tree origin/main
	repair
	if [ -n "$left" ]; then report_unfixed "main${steps:+ after$steps}: $left"; else main=$steps; fi
	if lower "$(workspace_version)" "${last#v}"; then sync=true; fi
	main_flagged=$(svelte_flagged)

	scan_release
	printf '%s\n' "last=$last" "release=${release# }" "main=${main# }" "npm=$npm" "advisories=$advisories" "sync=$sync" "unfixed=$unfixed"
}

# Dies unless every word of $2 matches the pattern $1.
valid() {
	for word in $2; do
		printf '%s\n' "$word" | grep -Eqx -- "$1" || die "malformed input: $word"
	done
}

# Applies the steps whose crate is still at the old version. Sets applied.
apply() {
	applied=
	for step in $1; do
		crate=${step%%[=~]*}
		locked "${crate%@*}" | grep -qxF -- "${crate#*@}" || continue
		case $step in
		*~) replace_yanked "$crate" ;;
		*) move "$crate" "${step#*=}" ;;
		esac
		applied="$applied $step"
	done
}

# Prints steps as "`name` old -> new" or "`name` old (yanked)", a crate that
# moved twice only once.
moves() {
	printf '%s\n' "$1" | tr ' ' '\n' | sed 's/@\([^@=~]*\)[=~]/ \1 /' | awk '
		NF {
			for (i = 1; i <= n && ($3 == "" || name[i] != $1 || to[i] != $2); i++);
			if (i > n) { n = i; name[i] = $1; from[i] = $2 }
			to[i] = $3
		}
		END { for (i = 1; i <= n; i++) printf "%s`%s` %s%s", (i > 1 ? ", " : ""), name[i], from[i], (to[i] == "" ? " (yanked)" : " -> " to[i]) }'
}

# Waits for the CI run started on commit $oid of $branch. The tagged commit
# never passes the ruleset of main, so this is its gate. Clippy may fail: the
# code is that of the last release, and a newer Rust only adds lints.
wait_ci() {
	tries=0
	until id=$(gh api "$API/actions/workflows/ci.yml/runs?event=workflow_dispatch&branch=$branch" \
		--jq "[.workflow_runs[] | select(.head_sha == \"$oid\" and .status == \"completed\")][0].id // empty") && [ -n "$id" ]; do
		tries=$((tries + 1))
		[ "$tries" -le 180 ] || die "CI of $branch has not finished after an hour and a half"
		sleep 30
	done
	jobs=$(gh api "$API/actions/runs/$id/jobs?per_page=100" --paginate --jq '.jobs[] | "\(.conclusion) \(.name)"') || die "cannot read the jobs of CI run $id"
	[ -n "$jobs" ] || die "CI run $id has no jobs"
	failed=$(printf '%s\n' "$jobs" | grep -Ev '^success |^[a-z_]+ Clippy$' || true)
	[ -z "$failed" ] || die "CI run $id of $branch did not pass: $(printf '%s' "$failed" | tr '\n' ',')"
}

# Dies when a release after $last exists or is under way on main.
still_last() {
	git fetch --quiet --tags origin main
	current=$(git show origin/main:Cargo.toml | workspace_version /dev/stdin)
	[ -n "$current" ] || die "cannot read the version of main"
	published || die "$last has no published release"
	if [ "$(last_release)" != "$last" ] || lower "${last#v}" "$current"; then
		die "main is at $current and the newest tag is $(last_release); a release after $last is the maintainer's"
	fi
}

# Releases the last release plus the fixes, from a branch off its tag. What main
# holds beyond that tag stays unreleased.
fix_release() {
	last=${LAST:?}
	still_last

	tree "$last"
	apply "$RELEASE_STEPS"
	if [ -n "$NPM" ]; then
		git checkout --quiet origin/main -- web/package.json web/package-lock.json
	fi
	if [ -z "$TRIAL" ] && git diff --quiet HEAD; then
		echo "$last already has the fixes; nothing to release"
		return
	fi

	version=$(next_patch "${last#v}")
	branch=release/v$version
	# With the deploy key of TAG_REMOTE: GitHub refuses the workflow token a
	# commit whose workflow files are not those of main.
	remote=${TAG_REMOTE:?}
	pr=
	title="Release $version: security update"
	# A run that was killed left its branch; it is replaced.
	found=$(git ls-remote "$remote" "refs/heads/$branch" | cut -f 1)
	if [ -n "$found" ]; then
		git fetch --quiet "$remote" "$found"
		[ "$(git log -1 --format='%an: %s' "$found")" = "github-actions[bot]: $title" ] || die "$branch on origin is not from an earlier security release"
	fi
	git checkout --quiet origin/main -- deny.toml
	set_version "$version"
	links=
	for id in $ADVISORIES; do
		links="$links${links:+, }[$id](https://rustsec.org/advisories/$id)"
	done
	what=$(moves "$applied")
	[ -z "$NPM" ] || what="$what${what:+, }the packages of the web UI"
	insert_section "$(new_section "$version" Security "Vulnerable or yanked dependencies updated: ${what:-none}${links:+ ($links)}. Otherwise Kanjo is the same as ${last#v}.")"
	commit "$title"
	oid=$(git rev-parse HEAD)
	trap withdraw EXIT
	git push --quiet --force-with-lease="refs/heads/$branch:$found" "$remote" "$oid:refs/heads/$branch"
	gh workflow run ci.yml --ref "$branch"
	wait_ci
	if [ -n "$TRIAL" ]; then
		echo "$oid could be tagged v$version: CI passed"
		return
	fi
	# CI took its time; the maintainer may have released since.
	still_last
	git push --quiet "$remote" "$oid:refs/tags/v$version"
	echo "v$version tagged at $oid; the Release workflow publishes it"
}

# Brings main the fixes it needs, and the version and changelog section of a
# release that was tagged off main.
fix_main() {
	git fetch --quiet --tags origin main
	last=$(last_release)
	tree origin/main
	apply "$MAIN_STEPS"
	title=
	body="Opened by the Security release workflow."
	if [ -n "$applied" ]; then
		title="Security update of dependencies"
		body="$body Updates crates that have an advisory or were yanked: $(moves "$applied")."
	fi
	current=$(workspace_version)
	if lower "$current" "${last#v}"; then
		title="$title${title:+; }Version and changelog of $last"
		body="$body Takes over the version of $last, which was tagged off main, and the changelog sections since $current."
		section=$(git show "$last:CHANGELOG.md" | awk -v from="## [${last#v}]" -v to="## [$current]" 'index($0, to) == 1 { end = 1; exit } index($0, from) == 1 { on = 1 } on; END { exit !(on && end) }') ||
			die "the changelog of $last does not lead from $current to it"
		set_version "${last#v}"
		insert_section "$section"
	fi
	if git diff --quiet; then
		echo "main needs no change"
		return
	fi
	propose "security/$(date -u +%Y-%m-%d)" "$title" "$body"
	scripts/issue.sh land "$pr"
	trap cleanup EXIT
	drop_branch
}

fix() {
	LAST=${LAST:-} RELEASE_STEPS=${RELEASE_STEPS:-} MAIN_STEPS=${MAIN_STEPS:-} NPM=${NPM:-} ADVISORIES=${ADVISORIES:-} TRIAL=${TRIAL:-}
	valid 'v[0-9]+\.[0-9]+\.[0-9]+' "$LAST"
	valid '[A-Za-z0-9_][A-Za-z0-9_-]*@[0-9][0-9A-Za-z.+-]*(~|=[0-9][0-9A-Za-z.+-]*)' "$RELEASE_STEPS $MAIN_STEPS"
	valid 'RUSTSEC-[0-9]{4}-[0-9]{4}' "$ADVISORIES"
	valid true "$NPM $TRIAL"
	code=0
	if [ -n "$RELEASE_STEPS$NPM$TRIAL" ]; then
		# Not "( ... ) || code=1": that would switch errexit off inside.
		set +e
		(
			set -e
			fix_release
		)
		code=$?
		set -e
	fi
	[ -n "$TRIAL" ] || fix_main
	exit "$code"
}

cd "$(dirname "$0")/.."
root=$(pwd)
work=
cmd=${1:-}
[ $# -eq 0 ] || shift
case $cmd in
plan) plan ;;
prepare) prepare "$@" ;;
run) run ;;
trial) trial ;;
scan) scan ;;
fix) fix ;;
*)
	echo "usage: scripts/weekly-release.sh plan | prepare <x.y.z> | run | trial | scan | fix" >&2
	exit 2
	;;
esac
