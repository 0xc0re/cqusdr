#!/usr/bin/env bash
# Prepares compose.sdrplay.yml for an SDRplay: fetches SDRplay's installer from SDRplay, shows
# the license in it, and asks. Only what you type yourself counts. Nothing of SDRplay's is
# installed before, and nothing outside of a Docker image after.
#
#   tools/sdrplay.sh
#
# Your answer is kept in the file .env in this folder, together with the SHA-256 of the very
# license you saw. If SDRplay changes it, you are asked again.
set -euo pipefail
cd "$(dirname "$0")/.."
words='I accept'
fail() { echo "sdrplay.sh: $*" >&2; exit 1; }
[[ -t 0 && -t 1 ]] || fail "a person has to read the license and answer, so this needs a terminal"
command -v docker >/dev/null || fail "Docker is not installed"

cat <<'TEXT'
An SDRplay only works with software by SDRplay Limited, which is not free software. This
fetches it from www.sdrplay.com, onto this computer and into a Docker image of its own.

Know before you go on:
  - It has a license of its own, which you accept or not. It is shown next.
  - The license lets the software send details of your device, such as its serial number, to
    SDRplay without asking again. compose.sdrplay.yml gives it no way to the internet.
  - Don't pass the finished image on to others.

TEXT
read -rp 'Fetch it and show the license? [y/N] ' answer
[[ $answer == [yY]* ]] || { echo 'Nothing was fetched.'; exit 1; }

arguments=()
for name in SDRPLAY_VERSION SDRPLAY_FROM SDRPLAY_SHA256; do
    value=${!name-}
    [[ -n $value || ! -e .env ]] || value=$(sed -n "s/^$name=//p" .env | tail -n 1)
    [[ -z $value ]] || arguments+=(--build-arg "$name=$value")
done
docker build --target sdrplay-license --tag cqusdr-sdrplay-license "${arguments[@]}" programs/radio ||
    fail "the license can't be shown, for the reason above. Nothing was changed"
text=$(mktemp)
trap 'rm -f "$text"' EXIT
docker run --rm --network none cqusdr-sdrplay-license >"$text"
sum=$(sha256sum "$text" | cut -d ' ' -f 1)
echo
${PAGER:-more} "$text"
echo
echo "That is the license (SHA-256 $sum)."
read -rp "If you accept it, type: $words
> " answer
[[ $answer == "$words" ]] || { echo 'You did not accept it, so nothing was changed.'; exit 1; }

new=$(mktemp .env.XXXXXX)
trap 'rm -f "$text" "$new"' EXIT
[[ ! -e .env ]] || { chmod --reference=.env "$new"; grep -vE '^(COMPOSE_FILE|SDRPLAY_LICENSE)=' .env >"$new" || true; }
printf 'COMPOSE_FILE=compose.sdrplay.yml\nSDRPLAY_LICENSE=accepted:%s\n' "$sum" >>"$new"
mv "$new" .env
echo "Kept in .env. Now: docker compose up --detach"
