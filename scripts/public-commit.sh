#!/bin/sh
# Commit an exported public tree (scripts/public-tree.sh) in the public repository, as the owner's GitHub noreply
# identity, then check what the commit carries. docs/RELEASING.md says when to run it.
#
#   sh scripts/public-commit.sh <public-dir> <noreply-address> <message>
#
# <public-dir> is either the fresh export itself (first publication: a new repository with one commit is made
# there) or a clone of the public repository whose files were replaced by an export (later releases). The address
# must end in @users.noreply.github.com. This script never adds a remote and never pushes.

set -eu

die() {
    printf 'public-commit: error: %s\n' "$*" >&2
    exit 2
}

[ $# -eq 3 ] || die "usage: sh scripts/public-commit.sh <public-dir> <noreply-address> <message>"
dir=$1 email=$2 message=$3
case "$email" in
    *[!A-Za-z0-9+._-]*@users.noreply.github.com | @*) die "not a GitHub noreply address: $email" ;;
    *@users.noreply.github.com) ;;
    *) die "not a GitHub noreply address: $email" ;;
esac
[ -d "$dir" ] || die "$dir is not a directory"
[ ! -e "$dir/.env" ] || die "$dir/.env exists: remove it, it must never be committed"

here=$(cd "$(dirname "$0")/.." && pwd -P)
dir=$(cd "$dir" && pwd -P)
case "$dir/" in
    "$here"/*) die "$dir is inside the private repository" ;;
esac

if [ ! -d "$dir/.git" ]; then
    git -C "$dir" init -q -b main
fi
[ ! -e "$dir/.git/objects/info/alternates" ] || die "$dir borrows objects from another repository (alternates)"
git -C "$dir" config user.name rpribau
git -C "$dir" config user.email "$email"
git -C "$dir" add -A
git -C "$dir" commit -q -m "$message"

# What the public history now says about its authors: only the noreply address.
who=$(git -C "$dir" log --format='%ae%n%ce' | sort -u)
[ "$who" = "$email" ] || die "the history carries other addresses: $(echo "$who" | tr '\n' ' ')"
printf 'public-commit: %s in %s (%s commit(s), author %s)\n' "$(git -C "$dir" rev-parse --short HEAD)" "$dir" \
    "$(git -C "$dir" rev-list --count HEAD)" "$email"
printf 'public-commit: remotes: %s\n' "$(git -C "$dir" remote | tr '\n' ' ')"
