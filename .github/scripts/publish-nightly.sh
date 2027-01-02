#!/usr/bin/env bash
# Puts the files of the folder $1, built from the commit that is checked out, into the pre-release "nightly" in place of
# those that it has. Needs gh with GH_REPO, the whole history and its tags.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
folder=$1
commit=$(git rev-parse HEAD)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# When somebody has run the tests of an older commit again.
if old=$(git rev-parse -q --verify 'refs/tags/nightly^{commit}') && [ "$old" != "$commit" ] && git merge-base --is-ancestor "$commit" "$old"; then
  echo "::notice::a newer nightly build is published already"
  exit 0
fi

sums=$(cd "$folder" && sha256sum -- nemu-nightly*)
echo "$sums" | tee "$folder/SHA256SUMS"
python3 "$here/nightly-notes.py" "$folder" > "$work/notes.md"

# GitHub sometimes does not answer, and stopping half-way would leave old and new files side by side.
again() { for wait in 5 15 45; do "$@" && return; sleep "$wait"; done; "$@"; }
find_or_create() {
  gh release view nightly > /dev/null 2>&1 ||
    gh release create nightly --prerelease --latest=false --target "$commit" --title 'Nemu Nightly' --notes-file "$work/notes.md"
}
again find_or_create
release=$(again gh api "repos/$GH_REPO/releases/tags/nightly" --jq .id)
assets() {
  local all
  all=$(gh api --paginate "repos/$GH_REPO/releases/$release/assets?per_page=100" --jq '.[] | "\(.id) \(.name)"') && echo "$all"
}
# It may be gone although the answer got lost.
remove() {
  gh api -X DELETE "repos/$GH_REPO/releases/assets/$1" || [[ $(gh api "repos/$GH_REPO/releases/assets/$1" 2>&1) == *"HTTP 404"* ]]
}

# All are uploaded before the first old one goes, so no link is dead for more than a moment.
mkdir "$work/next"
for file in "$folder"/*; do cp "$file" "$work/next/next-${file##*/}"; done
for file in "$work"/next/*; do again gh release upload nightly "$file" --clobber; done
list=$(again assets)
for file in "$folder"/*; do
  name=${file##*/}
  old=$(awk -v name="$name" '$2 == name { print $1 }' <<< "$list")
  new=$(awk -v name="next-$name" '$2 == name { print $1 }' <<< "$list")
  [ -z "$old" ] || again remove "$old"
  again gh api -X PATCH "repos/$GH_REPO/releases/assets/$new" -f name="$name" --silent
done
# What this build does not have must not look new.
list=$(again assets)
while read -r id name; do
  [ -e "$folder/$name" ] || again remove "$id"
done <<< "$list"

again gh release edit nightly --prerelease --latest=false --title 'Nemu Nightly' --notes-file "$work/notes.md"
again gh api -X PATCH "repos/$GH_REPO/git/refs/tags/nightly" -f sha="$commit" -F force=true --silent
