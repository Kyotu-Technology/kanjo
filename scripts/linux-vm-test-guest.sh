#!/bin/sh
# Runs inside the Ubuntu virtual machine started by scripts/linux-vm-test.sh,
# as the desktop user, from an autostart entry of the graphical session that
# the host logs in by typing the password at the GDM greeter. Not meant to be
# run by hand. shared/in-session tells the host that a session is running.
#
# First logon: installs the shared release archive with install.sh, connects a
# fixture Claude Code directory with "kanjo up --yes" (browser opening left on),
# records the systemd user unit and its state, kills the server to see the
# unit restart it, signs in with "kanjo open" through the Snap Firefox (cold and
# already running) and, when it is installed, the Flatpak Firefox, then reboots.
# Second logon: records whether the service came back, uninstalls and records
# what is left. Everything goes to result.txt on the shared folder; done.txt
# marks the end. Screenshots are asked of the host by writing shots/req-<name>.
# Not -e: a failing check is recorded and the run goes on.
set -u

share=/mnt/shared
log=$share/result.txt
state=$HOME/.cache/kanjo-vm-test
kanjo=$HOME/.local/bin/kanjo
data=${XDG_DATA_HOME:-$HOME/.local/share}/kanjo
unit=${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/kanjo.service
mkdir -p "$state"
: > "$share/in-session"

say() { printf '%s\n' "$*" >> "$log"; }
# rec LABEL SECONDS CMD...: runs CMD with a time limit and records its output and exit code.
rec() {
	label=$1
	limit=$2
	shift 2
	out=$(timeout "$limit" "$@" 2>&1)
	code=$?
	say "$label (exit $code): $out"
}
present() { if [ -e "$1" ]; then echo present; else echo absent; fi; }
now_ms() { date +%s%3N; }
shot() {
	f=$(printf '%s' "$1" | tr -c 'a-z0-9-' '-')
	: > "$share/shots/req-$f"
	i=0
	while [ ! -f "$share/shots/$f.png" ] && [ "$i" -lt 30 ]; do
		sleep 1
		i=$((i + 1))
	done
	if [ -f "$share/shots/$f.png" ]; then say "screenshot: $f.png"; else say "screenshot: $f.png not taken"; fi
}
# timed NAME CMD...: runs CMD in the background; wait_timed NAME records its output, exit code and duration.
timed() {
	n=$1
	shift
	(
		s=$(now_ms)
		timeout 180 "$@" > "$state/$n.out" 2>&1
		echo "exit $?, $(($(now_ms) - s)) ms" > "$state/$n.rc"
	) &
	timed_pid=$!
}
wait_timed() {
	wait "$timed_pid"
	say "$2 ($(cat "$state/$1.rc")): $(cat "$state/$1.out")"
}
server_url() { jq -r .url "$data/server.json" 2>/dev/null; }
health() {
	u=$(server_url)
	[ -n "$u" ] || u=http://127.0.0.1:4747/
	curl -sS --max-time 3 "${u}api/v1/health" 2>&1
}
unit_state() {
	say "$1 is-enabled: $(systemctl --user is-enabled kanjo.service 2>&1)"
	say "$1 is-active: $(systemctl --user is-active kanjo.service 2>&1)"
	say "$1 unit: $(systemctl --user show kanjo.service -p MainPID -p NRestarts -p ActiveState -p SubState -p Result -p ActiveEnterTimestamp 2>&1 | tr '\n' ' ')"
}
codes() { say "$1 login codes: $(find "$data/login" -type f 2>/dev/null | wc -l) launch pages: $(find "$data/open" -type f 2>/dev/null | wc -l)"; }
denials() {
	sudo -n journalctl -k -q --no-pager --since "@$1" 2>/dev/null | grep 'apparmor="DENIED"' | sed 's/.*apparmor="DENIED"/apparmor="DENIED"/' > "$state/denials"
	d=$(grep -F "$data/" "$state/denials" | sed 's/ pid=.*requested_mask/ requested_mask/' | sort -u)
	say "$2 AppArmor denials since the attempt naming the data directory: ${d:-(none)}; others: $(grep -c -v -F "$data/" "$state/denials"); kernel audit messages suppressed: $(sudo -n journalctl -k -q --no-pager --since "@$1" 2>/dev/null | grep -c 'callbacks suppressed')"
}
stop_browsers() {
	pkill -f '/snap/firefox/' 2>/dev/null
	flatpak kill org.mozilla.firefox 2>/dev/null
	pkill -x firefox 2>/dev/null
	i=0
	while pgrep -f firefox > /dev/null && [ "$i" -lt 10 ]; do
		sleep 1
		i=$((i + 1))
	done
	pkill -9 -f firefox 2>/dev/null
	sleep 1
}
# signin LABEL: runs kanjo open and records what it printed, how long it took,
# whether the login code was redeemed and what the screen showed meanwhile.
signin() {
	codes "$1 before:"
	say "$1 firefox processes before: $(pgrep -c -f firefox)"
	t=$(date +%s)
	timed open "$kanjo" --lang en open
	sleep 8
	shot "$1"
	wait_timed open "$1 kanjo open"
	codes "$1 after:"
	denials "$t" "$1"
}

finish() {
	say "=== done $(date -u +%Y-%m-%dT%H:%M:%SZ)"
	: > "$share/done.txt"
}

if [ ! -f "$state/phase2" ]; then
	trap finish EXIT
	say "=== start $(date -u +%Y-%m-%dT%H:%M:%SZ) | $(sed -n 's/^PRETTY_NAME=//p' /etc/os-release | tr -d '"') | kernel $(uname -r) | $(uname -m)"
	say "session: type=${XDG_SESSION_TYPE:-} desktop=${XDG_CURRENT_DESKTOP:-} wayland=${WAYLAND_DISPLAY:-} display=${DISPLAY:-} dbus=${DBUS_SESSION_BUS_ADDRESS:+set}"
	say "user manager: $(systemctl --user is-system-running 2>&1)"
	say "linger: $(loginctl show-user "$(id -un)" -p Linger 2>&1)"
	say "snap firefox: $(snap list firefox 2>&1 | tail -n 1)"
	say "snap confinement: $(snap debug confinement 2>&1)"
	say "flatpak firefox: $(flatpak list --app --columns=application,version,installation 2>/dev/null | grep -i firefox || echo '(not installed)')"
	say "default for text/html: $(xdg-mime query default text/html 2>&1)"
	say "default web browser: $(xdg-settings get default-web-browser 2>&1)"
	gsettings set org.gnome.desktop.session idle-delay 0
	gsettings set org.gnome.desktop.screensaver lock-enabled false
	say "secret service collections: $(busctl --user get-property org.freedesktop.secrets /org/freedesktop/secrets org.freedesktop.Secret.Service Collections 2>&1)"
	say "secret service default alias: $(busctl --user call org.freedesktop.secrets /org/freedesktop/secrets org.freedesktop.Secret.Service ReadAlias s default 2>&1)"
	say "login collection Locked: $(busctl --user get-property org.freedesktop.secrets /org/freedesktop/secrets/collection/login org.freedesktop.Secret.Collection Locked 2>&1)"
	shot desktop

	w=$HOME/kanjo-test
	mkdir -p "$w"
	cp "$share"/dist/* "$share/install.sh" "$w/"
	archive=$(find "$w" -maxdepth 1 -name 'kanjo-*.tar.gz' | head -n 1)
	say "archive: $(basename "$archive")"
	rec "install.sh" 120 sh "$w/install.sh" --archive "$archive"
	say "kanjo binary: $(present "$kanjo")"
	rec "version" 10 "$kanjo" --version

	mkdir -p "$HOME/.claude"
	cp -r "$share/projects" "$HOME/.claude/projects"
	printf '{"model":"opus"}\n' > "$HOME/.claude/settings.json"

	t=$(date +%s)
	timed up "$kanjo" --lang en up --yes
	sleep 10
	shot up
	wait_timed up "--- kanjo up --yes"
	codes "up after:"
	denials "$t" "up"
	say "unit file: $(present "$unit") at ${unit#"$HOME"/}"
	say "--- unit file"
	cat "$unit" >> "$log" 2>&1
	unit_state "after up"
	rec "service status" 20 "$kanjo" --lang en service status
	say "health after up: $(health)"
	say "ui after up: $(curl -s -o /dev/null -w '%{http_code}' --max-time 3 "$(server_url)")"
	token=$(cat "$data/access.token" 2>/dev/null)
	sys=$(curl -sS --max-time 5 -H "Authorization: Bearer $token" "$(server_url)api/v1/system")
	say "system: $(printf '%s' "$sys" | jq -c '{encrypted: .database.encrypted, key_source: .database.key_source, requests: .ingest.requests_stored, watcher: .ingest.watcher_running, statusline: .hooks.statusline_installed, service: .hooks.service_installed}' 2>&1)"
	say "system checks: $(printf '%s' "$sys" | jq -r '[.checks[] | "\(.id)=\(.status)"] | join(" ")' 2>&1)"
	rec "doctor" 30 "$kanjo" --lang en doctor
	say "secret service collections after up: $(busctl --user get-property org.freedesktop.secrets /org/freedesktop/secrets org.freedesktop.Secret.Service Collections 2>&1)"
	say "key file in data directory: $(present "$data/kanjo.key"); data directory: $(find "$data" -mindepth 1 -maxdepth 1 -printf '%f ' 2>&1)"
	say "journal: $(journalctl --user -u kanjo.service -q --no-pager -n 15 -o cat 2>&1 | tr '\n' '|')"

	pid=$(systemctl --user show kanjo.service -p MainPID --value)
	kill -9 "$pid"
	say "--- kill -9 of the server process $pid"
	sleep 15
	unit_state "15 s after kill -9"
	npid=$(systemctl --user show kanjo.service -p MainPID --value)
	if [ "$(systemctl --user is-active kanjo.service)" = active ] && [ "$npid" != "$pid" ] && [ "$npid" != 0 ]; then
		say "kill -9: restarted as process $npid"
	else
		say "kill -9: not restarted"
	fi
	sleep 2
	say "health after kill -9: $(health)"
	pid=$(systemctl --user show kanjo.service -p MainPID --value)
	kill -TERM "$pid"
	sleep 15
	unit_state "15 s after kill -TERM"
	systemctl --user start kanjo.service
	sleep 3
	say "health after systemctl --user start: $(health)"

	stop_browsers
	say "--- sign-in, Snap Firefox not running"
	signin "snap cold"
	say "--- sign-in, Snap Firefox already running"
	setsid /snap/bin/firefox about:blank > /dev/null 2>&1 &
	sleep 20
	signin "snap warm"
	say "--- control: the sign-in address handed to the browser directly"
	codes "direct before:"
	url=$(timeout 20 "$kanjo" open --json | jq -r .url)
	codes "direct after kanjo open --json:"
	xdg-open "$url" > /dev/null 2>&1
	sleep 10
	shot direct
	codes "direct after:"
	stop_browsers

	if flatpak info org.mozilla.firefox > /dev/null 2>&1; then
		xdg-mime default org.mozilla.firefox.desktop text/html x-scheme-handler/http x-scheme-handler/https
		say "default for text/html now: $(xdg-mime query default text/html 2>&1)"
		say "--- sign-in, Flatpak Firefox not running"
		signin "flatpak cold"
		say "--- sign-in, Flatpak Firefox already running"
		setsid flatpak run org.mozilla.firefox about:blank > /dev/null 2>&1 &
		sleep 20
		signin "flatpak warm"
		stop_browsers
		xdg-mime default firefox_firefox.desktop text/html x-scheme-handler/http x-scheme-handler/https
	else
		say "flatpak: not run (no Flatpak Firefox installed)"
	fi

	say "--- reboot"
	date +%s > "$state/phase2"
	rm -f "$share/in-session"
	trap - EXIT
	sync
	sudo -n systemctl reboot
	exit 0
fi

trap finish EXIT
say "=== after reboot $(date -u +%Y-%m-%dT%H:%M:%SZ), up $(cut -d' ' -f1 /proc/uptime) s"
say "linger after reboot: $(loginctl show-user "$(id -un)" -p Linger 2>&1)"
i=0
while [ "$(systemctl --user is-active kanjo.service)" != active ] && [ "$i" -lt 30 ]; do
	sleep 1
	i=$((i + 1))
done
unit_state "after reboot"
say "after reboot health: $(health)"
rec "after reboot service status" 20 "$kanjo" --lang en service status
shot after-reboot

rec "--- uninstall" 60 "$kanjo" --lang en uninstall --yes
sleep 3
say "unit file after uninstall: $(present "$unit")"
say "after uninstall is-enabled: $(systemctl --user is-enabled kanjo.service 2>&1)"
say "after uninstall is-active: $(systemctl --user is-active kanjo.service 2>&1)"
say "kanjo processes after uninstall: $(pgrep -c -x kanjo)"
say "health after uninstall: $(health)"
say "settings.json after uninstall: $(cat "$HOME/.claude/settings.json")"
