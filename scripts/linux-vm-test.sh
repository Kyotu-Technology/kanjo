#!/bin/sh
# Installs and runs Kanjo on Ubuntu 24.04 with a GNOME desktop in a throwaway
# virtual machine, to see the systemd user service and the sign-in from a
# sandboxed (Snap, and Flatpak when it installs) Firefox for real.
#
# QEMU runs in an alpine:3 container with /dev/kvm. The Ubuntu cloud image is
# set up by cloud-init: ubuntu-desktop-minimal, Firefox as a Snap, Firefox
# from Flathub, a user with a password, and an autostart entry that starts
# scripts/linux-vm-test-guest.sh inside that user's graphical session. This
# script logs the user in by typing the user name and password at the GDM
# greeter through the QEMU monitor, after the setup and again after the test's
# reboot, so PAM unlocks the login keyring as for a person. The guest script
# installs the release archive with install/install.sh, runs kanjo up, open
# and uninstall, reboots once in between and writes result.txt to a folder
# shared over 9p. Screenshots are taken from the QEMU monitor when the guest
# asks for them and at each login.
#
# Without --archive the x86_64 Linux archive and SHA256SUMS of release v0.2.0
# are downloaded with gh. Without --image the current Ubuntu 24.04 cloud image
# is downloaded and checked against its SHA256SUMS. With --out the result,
# the guest and serial logs and the screenshots are copied there at the end.
# Takes about 20 minutes and 7 GB of disk in a temporary directory, which is
# removed at the end together with the container. Needs Docker and /dev/kvm.
# Usage: scripts/linux-vm-test.sh [--archive kanjo-<version>-x86_64-unknown-linux-musl.tar.gz] [--image noble-server-cloudimg-amd64.img] [--out DIR]
# Prints the result and exits 0 when the service and sign-in checks ran and
# the service ones passed, 1 otherwise. Whether the browser signed in is
# recorded, not required.
set -eu

archive=''
image=''
out=''
while [ $# -gt 0 ]; do
	case $1 in
	--archive | --image | --out)
		[ $# -ge 2 ] || { echo "linux-vm-test: $1 needs a value" >&2; exit 1; }
		case $1 in
		--archive) archive=$2 ;;
		--image) image=$2 ;;
		*) out=$2 ;;
		esac
		shift 2
		;;
	*)
		echo "linux-vm-test: unknown argument $1 (usage: linux-vm-test.sh [--archive FILE] [--image FILE] [--out DIR])" >&2
		exit 1
		;;
	esac
done
if [ -n "$archive" ]; then
	[ -f "$archive" ] || { echo "linux-vm-test: $archive is not a file" >&2; exit 1; }
	case $archive in *-x86_64-unknown-linux-musl.tar.gz) ;; *) echo "linux-vm-test: $archive is not a kanjo-<version>-x86_64-unknown-linux-musl.tar.gz" >&2; exit 1 ;; esac
	archive=$(cd "$(dirname "$archive")" && pwd)/$(basename "$archive")
fi
[ -z "$image" ] || [ -f "$image" ] || { echo "linux-vm-test: $image is not a file" >&2; exit 1; }
if [ -n "$out" ]; then
	mkdir -p "$out"
	out=$(cd "$out" && pwd)
fi
[ -w /dev/kvm ] || { echo "linux-vm-test: /dev/kvm is not available" >&2; exit 1; }

repo=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/kanjo-linuxvm.XXXXXX")
name="kanjo-linuxvm-$$"
# shellcheck disable=SC2317,SC2329
cleanup() {
	docker rm -f "$name" >/dev/null 2>&1 || true
	echo "linux-vm-test: disk used in $work: $(du -sh "$work" 2>/dev/null | cut -f1)"
	if [ -n "$out" ]; then
		for f in result.txt guest.log; do
			[ ! -f "$work/shared/$f" ] || cp "$work/shared/$f" "$out/"
		done
		[ ! -f "$work/serial.log" ] || cp "$work/serial.log" "$out/"
		[ ! -f "$work/latest.png" ] || cp "$work/latest.png" "$out/"
		find "$work/shared/shots" -type f \( -name '*.png' -o -name '*.ppm' \) -exec cp {} "$out/" \; 2>/dev/null || true
	fi
	docker run --rm -v "$work":/w alpine:3 rm -rf /w/shared /w/seed >/dev/null 2>&1 || true
	rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 130' INT TERM

mkdir -p "$work/shared/dist" "$work/shared/shots" "$work/seed" "$work/dl"
if [ -n "$archive" ]; then
	cp "$archive" "$work/dl/"
	[ ! -f "$(dirname "$archive")/SHA256SUMS" ] || cp "$(dirname "$archive")/SHA256SUMS" "$work/dl/"
else
	echo "linux-vm-test: downloading the v0.2.0 release archive"
	gh release download v0.2.0 -R Kyotu-Technology/kanjo -D "$work/dl" -p 'kanjo-0.2.0-x86_64-unknown-linux-musl.tar.gz' -p SHA256SUMS
fi
an=$(basename "$(find "$work/dl" -name 'kanjo-*-x86_64-unknown-linux-musl.tar.gz' | head -n 1)")
cp "$work/dl/$an" "$work/shared/dist/"
if [ -f "$work/dl/SHA256SUMS" ] && awk -v n="$an" '{ f = $2; sub(/^\*/, "", f) } f == n { found = 1 } END { exit !found }' "$work/dl/SHA256SUMS"; then
	awk -v n="$an" '{ f = $2; sub(/^\*/, "", f) } f == n' "$work/dl/SHA256SUMS" > "$work/shared/dist/SHA256SUMS"
	(cd "$work/shared/dist" && sha256sum -c --quiet SHA256SUMS) || { echo "linux-vm-test: $an does not match its SHA256SUMS entry" >&2; exit 1; }
	echo "linux-vm-test: using $an with its entry from SHA256SUMS, which matches"
else
	(cd "$work/shared/dist" && sha256sum "$an" > SHA256SUMS)
	echo "linux-vm-test: using $an; no SHA256SUMS lists it, so the checksum was computed here and proves only that the copy is intact"
fi

if [ -n "$image" ]; then
	cp "$image" "$work/base.img"
else
	echo "linux-vm-test: downloading the Ubuntu 24.04 cloud image"
	base=https://cloud-images.ubuntu.com/noble/current
	curl -fsSL -o "$work/base.img" "$base/noble-server-cloudimg-amd64.img"
	curl -fsSL "$base/SHA256SUMS" | awk '$2 == "*noble-server-cloudimg-amd64.img" { print $1 "  base.img" }' > "$work/base.sums"
	[ -s "$work/base.sums" ] || { echo "linux-vm-test: the cloud image's SHA256SUMS does not list it" >&2; exit 1; }
	(cd "$work" && sha256sum -c --quiet base.sums) || { echo "linux-vm-test: the cloud image does not match its SHA256SUMS" >&2; exit 1; }
fi

cp "$repo/install/install.sh" "$work/shared/"
cp "$repo/scripts/linux-vm-test-guest.sh" "$work/shared/guest.sh"
cp -r "$repo/crates/kanjo-ingest/tests/fixtures/claude/projects" "$work/shared/projects"
password=$(od -An -tx1 -N12 /dev/urandom | tr -d ' \n')
cat > "$work/seed/user-data" <<EOF
#cloud-config
users:
  - name: tester
    gecos: Test User
    shell: /bin/bash
    groups: [sudo]
    sudo: ALL=(ALL) NOPASSWD:ALL
    lock_passwd: false
    plain_text_passwd: $password
bootcmd:
  - [sh, -c, 'mkdir -p /mnt/shared && mount -t 9p -o trans=virtio,version=9p2000.L,msize=262144 shared /mnt/shared']
package_update: true
packages: [ubuntu-desktop-minimal, jq, curl, flatpak]
write_files:
  - path: /etc/gdm3/greeter.dconf-defaults
    defer: true
    content: |
      [org/gnome/login-screen]
      disable-user-list=true
  - path: /home/tester/.config/autostart/kanjo-vm-test.desktop
    defer: true
    content: |
      [Desktop Entry]
      Type=Application
      Name=Kanjo VM test
      Exec=sh -c "sleep 20; sh /mnt/shared/guest.sh >> /mnt/shared/guest.log 2>&1"
      X-GNOME-Autostart-enabled=true
  - path: /home/tester/.config/gnome-initial-setup-done
    defer: true
    content: "yes"
runcmd:
  - [sh, -c, 'snap install firefox; snap refresh --hold firefox; snap list']
  # Installing the desktop leaves the network link without a DNS server until netplan is applied again.
  - [sh, -c, 'getent ahosts dl.flathub.org; grep "^hosts" /etc/nsswitch.conf; resolvectl dns; netplan apply; sleep 10; resolvectl dns']
  - [sh, -c, 'for i in 1 2 3 4 5; do flatpak remote-add --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo && flatpak install -y --noninteractive flathub org.mozilla.firefox && break; sleep 15; done; flatpak list --app']
  - [sh, -c, 'apt-get remove -y update-notifier; chown -R tester:tester /home/tester && systemctl set-default graphical.target']
power_state:
  mode: reboot
  timeout: 60
  condition: true
EOF
printf 'instance-id: kanjo-linuxvm\nlocal-hostname: kanjo-linuxvm\n' > "$work/seed/meta-data"
chmod -R a+rwX "$work"

echo "linux-vm-test: installing the desktop and starting the test (this is the slow part)"
docker run -d --name "$name" --device=/dev/kvm -v "$work":/work -v "$work/shared":/shared --stop-timeout 30 alpine:3 sh -ec '
	apk add -q qemu-system-x86_64 qemu-img qemu-hw-display-virtio-vga xorriso socat >/dev/null
	cd /work
	xorriso -as mkisofs -quiet -o seed.iso -V cidata -J -r seed
	qemu-img create -q -f qcow2 -F qcow2 -b /work/base.img disk.qcow2 40G
	exec qemu-system-x86_64 -accel kvm -cpu host -smp 4 -m 8G -machine q35 \
		-drive file=/work/disk.qcow2,if=virtio -drive file=/work/seed.iso,media=cdrom \
		-netdev user,id=n0 -device virtio-net-pci,netdev=n0 \
		-virtfs local,path=/shared,mount_tag=shared,security_model=mapped-xattr,id=fs0 \
		-vga virtio -display none -monitor unix:/work/mon.sock,server,nowait -serial file:/work/serial.log' >/dev/null

monitor() {
	docker exec "$name" sh -c "printf '%s\n' '$1' | socat - UNIX-CONNECT:/work/mon.sock" >/dev/null 2>&1 || true
}
screendump() { monitor "screendump $1 -f png"; }
type_keys() {
	keys=$1
	while [ -n "$keys" ]; do
		rest=${keys#?}
		monitor "sendkey ${keys%"$rest"}"
		keys=$rest
	done
	monitor "sendkey ret"
}
# Logs in at the GDM greeter as a person would, user name then password, so
# PAM unlocks (or creates) the login keyring.
login() {
	logins=$((logins + 1))
	monitor "sendkey shift"
	sleep 2
	screendump "/shared/shots/login-$logins-before.png"
	type_keys tester
	sleep 3
	type_keys "$password"
	sleep 15
	screendump "/shared/shots/login-$logins-after.png"
}
waited=0
logins=0
boots=0
booted=0
tried=0
session_boot=0
while [ ! -f "$work/shared/done.txt" ]; do
	n=$(grep -a -c 'Reached target.*graphical\.target' "$work/serial.log" 2>/dev/null || true)
	if [ "${n:-0}" -gt "$boots" ]; then
		boots=$n
		booted=$waited
	fi
	[ ! -f "$work/shared/in-session" ] || session_boot=$boots
	if [ "$boots" -ge 2 ] && [ "$boots" -gt "$session_boot" ] && [ $((waited - booted)) -ge 40 ] && [ $((waited - tried)) -ge 90 ] && [ "$logins" -lt 10 ]; then
		login
		tried=$waited
	fi
	[ "$waited" -lt 9000 ] || { echo "linux-vm-test: no result after 150 minutes" >&2; tail -n 40 "$work/serial.log" >&2; exit 1; }
	[ "$(docker inspect -f '{{.State.Running}}' "$name" 2>/dev/null)" = true ] || { echo "linux-vm-test: the virtual machine stopped" >&2; docker logs --tail 40 "$name" >&2 2>&1; exit 1; }
	for req in "$work"/shared/shots/req-*; do
		[ -e "$req" ] || continue
		shot=${req##*/req-}
		screendump "/shared/shots/$shot.png"
		rm -f "$req"
	done
	[ $((waited % 60)) -ne 0 ] || screendump /work/latest.png
	sleep 2
	waited=$((waited + 2))
done

result="$work/shared/result.txt"
cat "$result"
fail=0
for expect in "install.sh (exit 0)" "kanjo binary: present" "unit file: present" "after up is-enabled: enabled" "after up is-active: active" "health after up: {\"status\":\"ok\"" "kill -9: restarted" "after reboot is-active: active" "after reboot health: {\"status\":\"ok\"" "snap cold kanjo open (exit 0" "snap warm kanjo open (exit 0" "unit file after uninstall: absent" "kanjo processes after uninstall: 0"; do
	grep -qF "$expect" "$result" || { echo "linux-vm-test: MISSING: $expect" >&2; fail=1; }
done
grep -E "^(snap|flatpak) (cold|warm) kanjo open|^flatpak: " "$result" | sed 's/^/linux-vm-test: /'
echo "linux-vm-test: password logins typed at the GDM greeter: $logins"
[ "$fail" -eq 0 ] && echo "linux-vm-test: passed"
exit "$fail"
