#!/usr/bin/env bash
# Builds the indexes that make `desktop/` in the download bucket an apt and a
# dnf repository, signed with the Zebu packages key.
#
#   LINUX_PACKAGES_KEY="$(cat key.asc)" \
#   scripts/linux-repo.sh --dir upload --version 0.2.13 --out linux-repo
#
# The packages themselves are not copied: the indexes name the files that are
# already at `desktop/<version>/`. What is written here goes beside them:
#
#   dists/stable/…   apt   (deb https://app-downloads.zebu.work/desktop stable main)
#   repodata/…       dnf   (baseurl=https://app-downloads.zebu.work/desktop)
#
# Each release lists only itself. scripts/publish-r2.sh uploads the tree after
# the packages and before the updater manifest.
#
# Needs gpg, apt-ftparchive (apt-utils) and createrepo_c (createrepo-c).
set -euo pipefail

die() { printf 'linux-repo: %s\n' "$*" >&2; exit 1; }

dir='' version='' out=''
while [ $# -gt 0 ]; do
    [ $# -ge 2 ] || die "$1 needs a value"
    case $1 in
        --dir) dir=$2 ;;
        --version) version=$2 ;;
        --out) out=$2 ;;
        *) die "unknown option '$1'" ;;
    esac
    shift 2
done
[ -d "$dir" ] || die "--dir '$dir' is not a directory"
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || die "--version '$version' is not X.Y.Z"
[ -n "$out" ] || die "--out is required"
[ ! -e "$out" ] || die "--out '$out' already exists"
[ -n "${LINUX_PACKAGES_KEY:-}" ] || die "LINUX_PACKAGES_KEY is not set (the private key; see docs/release.md)"
for tool in gpg apt-ftparchive createrepo_c; do
    command -v "$tool" >/dev/null || die "$tool is not installed"
done

one() { # suffix
    local found=("$dir"/*"$1")
    [ -f "${found[0]}" ] && [ ${#found[@]} -eq 1 ] || die "expected exactly one $1 in $dir"
    basename -- "${found[0]}"
}
deb=$(one .deb)
rpm=$(one .rpm)

work=$(mktemp -d)
export GNUPGHOME="$work/gnupg"
trap 'gpgconf --kill all 2>/dev/null || true; rm -rf "$work"' EXIT
mkdir -m 700 "$GNUPGHOME"
printf '%s\n' "$LINUX_PACKAGES_KEY" | gpg --batch --quiet --import || die "LINUX_PACKAGES_KEY is not a usable key"
fingerprint() { gpg --batch --with-colons "$@" 2>/dev/null | awk -F: '/^fpr/{print $10; exit}'; }
# A repository signed with any other key than the one inside the packages is
# refused by every installed copy.
public="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)/src-tauri/packaging/zebu-packages.asc"
[ "$(fingerprint --list-secret-keys)" = "$(fingerprint --show-keys "$public")" ] \
    || die "LINUX_PACKAGES_KEY does not belong to $public"
sign() { gpg --batch --yes --quiet --digest-algo SHA256 "$@"; }

# --- apt --------------------------------------------------------------------
suite="$out/dists/stable"
index="$suite/main/binary-amd64"
mkdir -p "$index" "$work/deb"
cp -- "$dir/$deb" "$work/deb/"
(cd "$work" && apt-ftparchive packages deb) | sed "s#^Filename: deb/#Filename: $version/#" > "$index/Packages"
grep -q "^Version: $version\$" "$index/Packages" || die "$deb is not version $version"
gzip -9nk "$index/Packages"
# by-hash: apt fetches the index by its checksum, so one that is replaced while
# somebody is updating does not read as damaged.
mkdir -p "$index/by-hash/SHA256"
for file in Packages Packages.gz; do
    cp "$index/$file" "$index/by-hash/SHA256/$(sha256sum "$index/$file" | cut -d' ' -f1)"
done
apt-ftparchive \
    -o APT::FTPArchive::Release::Origin=Zebu -o APT::FTPArchive::Release::Label=Zebu \
    -o APT::FTPArchive::Release::Suite=stable -o APT::FTPArchive::Release::Codename=stable \
    -o APT::FTPArchive::Release::Components=main -o APT::FTPArchive::Release::Architectures=amd64 \
    -o APT::FTPArchive::Release::Acquire-By-Hash=yes \
    release "$suite" > "$work/Release"
mv "$work/Release" "$suite/Release"
sign --clearsign -o "$suite/InRelease" "$suite/Release"
sign --armor --detach-sign -o "$suite/Release.gpg" "$suite/Release"

# --- dnf --------------------------------------------------------------------
mkdir "$work/rpm"
cp -- "$dir/$rpm" "$work/rpm/"
createrepo_c --quiet --no-database --location-prefix "$version" -o "$work/rpm" "$work/rpm"
cp -r "$work/rpm/repodata" "$out/repodata"
sign --armor --detach-sign -o "$out/repodata/repomd.xml.asc" "$out/repodata/repomd.xml"

find "$out" -type f | sort
