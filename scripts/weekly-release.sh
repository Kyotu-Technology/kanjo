#!/bin/sh
# Weekly release of dependency updates (.github/workflows/weekly-release.yml).
#
#   scripts/weekly-release.sh plan              next version, or why none (exit 3)
#   scripts/weekly-release.sh prepare <x.y.z>   write version and changelog into the tree
#   scripts/weekly-release.sh run               plan, prepare, pull request, CI, merge, tag, Release
#
# plan names a version only when every commit on main since the last release
# tag is a merged Dependabot pull request, the commits change nothing but
# dependency manifests, lockfiles and workflow pins, and at least one lockfile
# changed. Anything else is left to the maintainer. run needs gh with a token
# that may write contents, pull requests and actions, and git set up to push.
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

workspace_version() {
	sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml
}

plan() {
	last=$(git describe --tags --abbrev=0 --match 'v[0-9]*' --exclude '*-*' origin/main) || die "no release tag on main"
	current=$(workspace_version)
	[ "v$current" = "$last" ] || skip "the workspace version $current is not the last release $last"
	commits=$(git rev-list "$last..origin/main")
	[ -n "$commits" ] || skip "nothing merged since $last"
	for c in $commits; do
		who=$(gh api "$API/commits/$c/pulls" --jq '[.[] | select(.merged_at != null) | .user.login] | join(" ")') || die "cannot read the pull request of $c"
		[ "$who" = "dependabot[bot]" ] || skip "$c is not a merged Dependabot pull request"
	done
	files=$(git diff --name-only "$last" origin/main)
	other=$(printf '%s\n' "$files" | grep -Ev '^(Cargo\.lock|Cargo\.toml|crates/[^/]+/Cargo\.toml|web/package\.json|web/package-lock\.json|\.github/workflows/[^/]+\.yml)$' || true)
	[ -z "$other" ] || skip "changes outside manifests, lockfiles and workflows: $(printf '%s' "$other" | tr '\n' ' ')"
	printf '%s\n' "$files" | grep -Eq '^(Cargo\.lock|web/package-lock\.json)$' || skip "no lockfile changed, so the binary is the same"
	case $current in
	*[!0-9.]* | *.*.*.* | .* | *. | *..*) die "cannot read the version $current" ;;
	*.*.*) echo "${current%.*}.$((${current##*.} + 1))" ;;
	*) die "cannot read the version $current" ;;
	esac
}

replace() {
	sed "$2" "$1" >"$1.tmp"
	mv "$1.tmp" "$1"
}

prepare() {
	[ $# -eq 1 ] || die "prepare needs a version"
	new=$1
	old=$(workspace_version)
	[ -n "$old" ] || die "no version in [workspace.package]"
	awk '/^## \[Unreleased\]/ { on = 1; next } on && /^## / { exit } on && NF { bad = 1 } END { exit bad }' CHANGELOG.md ||
		die "CHANGELOG.md has entries under Unreleased; this release is the maintainer's"
	old_re=$(printf '%s' "$old" | sed 's/\./\\./g')
	replace Cargo.toml "/^\[workspace.package\]/,/^\[/s/^version = \"$old_re\"/version = \"$new\"/"
	set +f
	for f in crates/*/Cargo.toml; do
		replace "$f" "s/^\(kanjo-[a-z]* = { version = \)\"$old_re\"/\1\"$new\"/"
	done
	set -f
	cargo update --workspace --quiet
	awk -v v="$new" -v d="$(date -u +%Y-%m-%d)" '
		{ print }
		/^## \[Unreleased\]/ {
			print ""
			print "## [" v "] - " d
			print ""
			print "### Changed"
			print ""
			print "- Dependency updates only; Kanjo behaves as in " old "."
		}' old="$old" CHANGELOG.md >CHANGELOG.md.tmp
	mv CHANGELOG.md.tmp CHANGELOG.md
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
	branch="release/v$version"
	[ -z "$(git ls-remote --heads origin "$branch")" ] || die "$branch exists on origin; an earlier run stopped half way"
	prepare "$version"
	git checkout --quiet -b "$branch"
	git -c user.name='github-actions[bot]' -c user.email='41898282+github-actions[bot]@users.noreply.github.com' \
		commit --quiet --all --message "Release $version: dependency updates"
	git push --quiet origin "$branch"
	url=$(gh pr create --base main --head "$branch" --title "Release $version: dependency updates" \
		--body "Opened by the Weekly release workflow: every commit since the last release is a Dependabot update. It sets the version and the changelog section; the tag and the release follow the merge.")
	pr=${url##*/}
	# A pull request opened with the workflow token does not start CI by itself.
	gh workflow run ci.yml --ref "$branch"
	scripts/issue.sh land "$pr"
	oid=$(gh pr view "$pr" --json mergeCommit --jq .mergeCommit.oid)
	parent=$(gh api "$API/commits/$oid" --jq '.parents[0].sha')
	[ "$parent" = "$base" ] || die "main moved during the release, so $oid may hold more than dependency updates; it is not tagged"
	gh api "$API/git/refs" -f ref="refs/tags/v$version" -f sha="$oid" >/dev/null
	gh workflow run release.yml --ref "v$version"
	echo "v$version tagged at $oid; the Release workflow publishes it"
}

cd "$(dirname "$0")/.."
cmd=${1:-}
[ $# -eq 0 ] || shift
case $cmd in
plan) plan ;;
prepare) prepare "$@" ;;
run) run ;;
*)
	echo "usage: scripts/weekly-release.sh plan | prepare <x.y.z> | run" >&2
	exit 2
	;;
esac
