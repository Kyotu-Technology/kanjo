#!/bin/sh
# Installs and runs Kanjo on a real Windows 11 in a throwaway virtual machine:
# cross-builds kanjo.exe (x86_64-pc-windows-gnu) and packs it with
# scripts/release-package.sh, or takes a release zip given with --zip, lets
# Windows install itself unattended (dockurr/windows, evaluation image
# downloaded from Microsoft, needs KVM) and runs scripts/windows-vm-test.ps1
# inside it at first logon.
#
# The image's own answer file turns UAC off. A copy of it, taken from the image
# at run time, is mounted in its place with EnableLUA true and elevation without
# a prompt during setup; the guest script restores the default prompt before
# the tests, so a limited token is a real one. The copy replaces the bundled
# file rather than being given as /custom.xml, because dockurr does not stage
# the first-logon script that starts the test for a custom answer file.
#
# With --zip the build is skipped. A SHA256SUMS next to the zip is used when it
# lists the zip; otherwise the checksum is computed here. With
# --winget-manifest the guest also installs Kanjo with winget from that local
# manifest directory, which downloads the archive the manifest names
# (non-elevated first, elevated when that is refused), runs
# kanjo up with the WinGet copy and records the executable path written into
# settings.json, the Run key and the service launcher, then polls the
# dashboard for up to 30 seconds. With --winget-upgrade-from it first installs
# the version of that manifest directory instead, runs kanjo up with it, then
# upgrades to the --winget-manifest version and records whether the paths
# kanjo up wrote still start the new version and the dashboard answers.
#
# Takes about 45 minutes and 20 GB of disk in a temporary directory, which is
# removed at the end together with the machine. Needs Docker and /dev/kvm, and
# unzip for --zip.
# Usage: scripts/windows-vm-test.sh [--zip kanjo-<version>-<target>.zip] [--winget-manifest <dir> [--winget-upgrade-from <dir>]]
# Prints the result and exits 0 when every check passed, 1 on a failure, and 2
# when the checks passed but the WinGet step did not run because the Windows
# image has no WinGet.
set -eu

zip=''
manifest=''
from=''
while [ $# -gt 0 ]; do
	case $1 in
	--zip)
		[ $# -ge 2 ] || { echo "windows-vm-test: --zip needs a file" >&2; exit 1; }
		zip=$2
		shift 2
		;;
	--winget-manifest)
		[ $# -ge 2 ] || { echo "windows-vm-test: --winget-manifest needs a directory" >&2; exit 1; }
		manifest=$2
		shift 2
		;;
	--winget-upgrade-from)
		[ $# -ge 2 ] || { echo "windows-vm-test: --winget-upgrade-from needs a directory" >&2; exit 1; }
		from=$2
		shift 2
		;;
	*)
		echo "windows-vm-test: unknown argument $1 (usage: windows-vm-test.sh [--zip FILE] [--winget-manifest DIR [--winget-upgrade-from DIR]])" >&2
		exit 1
		;;
	esac
done
if [ -n "$zip" ]; then
	[ -f "$zip" ] || { echo "windows-vm-test: $zip is not a file" >&2; exit 1; }
	case $zip in *.zip) ;; *) echo "windows-vm-test: $zip is not a .zip file" >&2; exit 1 ;; esac
	command -v unzip >/dev/null || { echo "windows-vm-test: --zip needs unzip to check the archive" >&2; exit 1; }
	unzip -Z1 "$zip" 2>/dev/null | grep -qE '(^|/)kanjo\.exe$' || { echo "windows-vm-test: $zip is not a zip that holds kanjo.exe" >&2; exit 1; }
	zip=$(cd "$(dirname "$zip")" && pwd)/$(basename "$zip")
fi
if [ -n "$manifest" ]; then
	[ -d "$manifest" ] || { echo "windows-vm-test: $manifest is not a directory" >&2; exit 1; }
	manifest=$(cd "$manifest" && pwd)
	grep -qs '^PackageIdentifier:' "$manifest"/*.yaml || { echo "windows-vm-test: $manifest holds no .yaml manifest with a PackageIdentifier" >&2; exit 1; }
	version=$(sed -n 's/^PackageVersion:[[:space:]]*\([^[:space:]]*\).*/\1/p' "$manifest"/*.yaml | head -n 1 | tr -d "\"'")
	[ -n "$version" ] || { echo "windows-vm-test: $manifest holds no PackageVersion" >&2; exit 1; }
fi
if [ -n "$from" ]; then
	[ -n "$manifest" ] || { echo "windows-vm-test: --winget-upgrade-from needs --winget-manifest" >&2; exit 1; }
	[ -d "$from" ] || { echo "windows-vm-test: $from is not a directory" >&2; exit 1; }
	from=$(cd "$from" && pwd)
	grep -qs '^PackageIdentifier:' "$from"/*.yaml || { echo "windows-vm-test: $from holds no .yaml manifest with a PackageIdentifier" >&2; exit 1; }
	from_version=$(sed -n 's/^PackageVersion:[[:space:]]*\([^[:space:]]*\).*/\1/p' "$from"/*.yaml | head -n 1 | tr -d "\"'")
	if [ -z "$from_version" ] || [ "$from_version" = "$version" ]; then
		echo "windows-vm-test: $from must hold a PackageVersion other than $version" >&2
		exit 1
	fi
fi

repo=$(cd "$(dirname "$0")/.." && pwd)
[ -n "$zip" ] || [ -d "$repo/web/dist" ] || { echo "windows-vm-test: build the UI first (cd web && npm ci && npm run build)" >&2; exit 1; }
[ -w /dev/kvm ] || { echo "windows-vm-test: /dev/kvm is not available" >&2; exit 1; }

work=$(mktemp -d "${TMPDIR:-/tmp}/kanjo-winvm.XXXXXX")
name="kanjo-winvm-$$"
# shellcheck disable=SC2317,SC2329
cleanup() {
	docker rm -f "$name" >/dev/null 2>&1 || true
	docker run --rm -v "$work":/w alpine:3 rm -rf /w/storage /w/shared >/dev/null 2>&1 || true
	rm -rf "$work"
}
trap cleanup EXIT INT TERM

mkdir -p "$work/shared/bins/bin-x86_64-pc-windows-gnu" "$work/shared/dist" "$work/oem" "$work/storage"
chmod -R 777 "$work"

if [ -n "$zip" ]; then
	zipname=$(basename "$zip")
	cp "$zip" "$work/shared/dist/$zipname"
	sums="$(dirname "$zip")/SHA256SUMS"
	if [ -f "$sums" ] && awk -v n="$zipname" '{ f = $2; sub(/^\*/, "", f) } f == n { found = 1 } END { exit !found }' "$sums"; then
		awk -v n="$zipname" '{ f = $2; sub(/^\*/, "", f) } f == n' "$sums" > "$work/shared/dist/SHA256SUMS"
		(cd "$work/shared/dist" && sha256sum -c --quiet SHA256SUMS) || { echo "windows-vm-test: $zipname does not match its entry in $sums" >&2; exit 1; }
		echo "windows-vm-test: using $zipname with its entry from $sums, which matches"
	else
		(cd "$work/shared/dist" && sha256sum "$zipname" > SHA256SUMS)
		echo "windows-vm-test: using $zipname; no SHA256SUMS next to it lists it, so the checksum was computed here and proves only that the copy is intact"
	fi
else
	echo "windows-vm-test: building kanjo.exe"
	docker run --rm -v "$repo":/src:ro -v "$work/shared/bins/bin-x86_64-pc-windows-gnu":/out -w /src -e CARGO_TARGET_DIR=/tmp/target rust:1 sh -ec '
		apt-get update -qq >/dev/null
		apt-get install -y -qq mingw-w64 perl make >/dev/null
		rustup target add x86_64-pc-windows-gnu >/dev/null
		cargo build --release --locked -p kanjo --target x86_64-pc-windows-gnu
		cp /tmp/target/x86_64-pc-windows-gnu/release/kanjo.exe /out/
		chmod 666 /out/kanjo.exe'

	VERSION=0.1.0 SOURCE_DATE_EPOCH=$(git -C "$repo" log -1 --format=%ct) sh "$repo/scripts/release-package.sh" "$work/shared/bins" "$work/shared/dist"
	(cd "$work/shared/dist" && sha256sum kanjo-* > SHA256SUMS)
fi
[ -z "$manifest" ] || cp -r "$manifest" "$work/shared/winget"
[ -z "$from" ] || cp -r "$from" "$work/shared/winget-from"
cp "$repo/install/install.ps1" "$work/shared/"
cp -r "$repo/crates/kanjo-ingest/tests/fixtures/claude/projects" "$work/shared/projects"
now=$(date +%s)
printf '{"cwd":"C:\\\\work\\\\app","session_id":"winvm-session-1","model":{"id":"claude-opus-5-5","display_name":"Opus"},"version":"2.1.332","cost":{"total_cost_usd":2.5},"context_window":{"context_window_size":200000,"used_percentage":30},"rate_limits":{"five_hour":{"used_percentage":47,"resets_at":%s},"seven_day":{"used_percentage":63,"resets_at":%s}}}\n' "$((now + 14400))" "$((now + 345600))" > "$work/shared/payload.json"
cp "$repo/scripts/windows-vm-test.ps1" "$work/oem/run-test.ps1"
printf '@echo off\r\npowershell -NoProfile -ExecutionPolicy Bypass -File "C:\\OEM\\run-test.ps1" > "C:\\OEM\\bat.log" 2>&1\r\n' > "$work/oem/install.bat"
image=dockurr/windows
docker run --rm --entrypoint cat "$image" /run/assets/win11x64.xml > "$work/bundled.xml"
if [ "$(grep -c '<EnableLUA>false</EnableLUA>' "$work/bundled.xml")" -ne 1 ] || [ "$(grep -c 'Unattend.vbs specialize</Path>' "$work/bundled.xml")" -ne 1 ]; then
	echo "windows-vm-test: the image's win11x64.xml no longer has the EnableLUA and specialize entries this script changes" >&2
	exit 1
fi
sed -e 's|<EnableLUA>false</EnableLUA>|<EnableLUA>true</EnableLUA>|' -e '/Unattend\.vbs specialize<\/Path>/,/<\/RunSynchronousCommand>/{
/<\/RunSynchronousCommand>/a\
        <RunSynchronousCommand wcm:action="add"><Order>2</Order><Path>reg.exe add "HKLM\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Policies\\System" /v ConsentPromptBehaviorAdmin /t REG_DWORD /d 0 /f</Path><Description>Elevate without a prompt until the test restores the default</Description></RunSynchronousCommand>
}' "$work/bundled.xml" > "$work/win11x64.xml"
docker run --rm --entrypoint xmlstarlet -v "$work/win11x64.xml":/a.xml:ro "$image" val -q -w /a.xml || { echo "windows-vm-test: the changed answer file is not well-formed XML" >&2; exit 1; }
chmod -R a+rwX "$work" 2>/dev/null || true

echo "windows-vm-test: installing Windows 11 (this is the slow part)"
docker run -d --name "$name" --device=/dev/kvm --device=/dev/net/tun --cap-add NET_ADMIN \
	-e VERSION=11 -e RAM_SIZE=8G -e CPU_CORES=4 -e DISK_SIZE=48G \
	-v "$work/storage":/storage -v "$work/oem":/oem -v "$work/shared":/data -v "$work/win11x64.xml":/run/assets/win11x64.xml:ro \
	--stop-timeout 60 "$image" >/dev/null

waited=0
while [ ! -f "$work/shared/done.txt" ]; do
	[ "$waited" -lt 7200 ] || { echo "windows-vm-test: no result after 120 minutes" >&2; docker logs --tail 40 "$name" >&2 2>&1; exit 1; }
	[ "$(docker inspect -f '{{.State.Running}}' "$name" 2>/dev/null)" = true ] || { echo "windows-vm-test: the virtual machine stopped" >&2; docker logs --tail 40 "$name" >&2 2>&1; exit 1; }
	sleep 20
	waited=$((waited + 20))
done

result="$work/shared/result.txt"
tr -d '\r' < "$result"
fail=0
for expect in "UAC: EnableLUA=1" "SHA-256 checksum: verified" "exe exists: True" "ui: 200" "encrypted=True" "watcher=True" "service=True" "confidence=official" "kanjo processes after uninstall: 0"; do
	grep -qF "$expect" "$result" || { echo "windows-vm-test: MISSING: $expect" >&2; fail=1; }
done
for expect in 'health: {"status":"ok"' 'second up dashboard: answered'; do
	tr -d '\r' < "$result" | grep -q "^$expect" || { echo "windows-vm-test: MISSING: $expect" >&2; fail=1; }
done
if ! grep -qE "watcher: requests before=([0-9]+) after=" "$result" || grep -qE "watcher: requests before=([0-9]+) after=\1 " "$result"; then
	echo "windows-vm-test: the watcher did not pick up the appended request" >&2
	fail=1
fi
if [ -n "$manifest" ]; then
	if grep -qF "winget: not available" "$result"; then
		if [ "$fail" -eq 0 ]; then
			echo "windows-vm-test: the other checks passed, but this Windows image has no WinGet, so the WinGet step did not run" >&2
			exit 2
		fi
		echo "windows-vm-test: this Windows image has no WinGet, so the WinGet step did not run" >&2
	else
		for expect in "token elevated: False" "winget installed: yes" "winget kanjo exe: " "winget recorded in settings.json: " "winget recorded in Run key: " "winget recorded in service .vbs: " "winget dashboard after up: answered"; do
			grep -qF "$expect" "$result" || { echo "windows-vm-test: MISSING: $expect" >&2; fail=1; }
		done
		! grep -qE "^winget recorded in (settings.json|Run key|service .vbs): \(none\)" "$result" || { echo "windows-vm-test: kanjo up with the WinGet copy recorded no path" >&2; fail=1; }
		if [ -n "$from" ]; then
			for expect in "upgrade settings.json path runs: kanjo $version" "upgrade service .vbs path runs: kanjo $version" "upgrade dashboard after the next logon: answered"; do
				tr -d '\r' < "$result" | grep -qE "^$(printf '%s' "$expect" | sed 's/[.[\*^$]/\\&/g')( |$)" || { echo "windows-vm-test: MISSING: $expect" >&2; fail=1; }
			done
		fi
		tr -d '\r' < "$result" | grep -E "^(winget (installed|kanjo exe|recorded in|dashboard)|upgrade )" | sed 's/^/windows-vm-test: /'
	fi
fi
[ "$fail" -eq 0 ] && echo "windows-vm-test: passed"
exit "$fail"
