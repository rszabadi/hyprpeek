#!/bin/sh
# Turns a folder with the .deb into a repository for apt, signed with our key: packaging/apt.sh folder
set -eu
key=$(dirname "$(realpath "$0")")/hyprpeek.asc
cd "$1"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

apt-ftparchive packages . > Packages
o=APT::FTPArchive::Release::
apt-ftparchive -o ${o}Origin=hyprpeek -o ${o}Label=hyprpeek -o ${o}Architectures="$(dpkg --print-architecture)" \
  release . > "$work/Release"
gpg --batch --yes --local-user "hyprpeek packages" --clearsign -o InRelease "$work/Release"

# Would the people who have our public key accept it?
gpg --batch --yes --dearmor -o "$work/key.gpg" "$key"
gpgv --keyring "$work/key.gpg" InRelease
