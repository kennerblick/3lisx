#!/bin/bash
# Installs the package with get.sh from a folder instead of a release. Checks that nothing is
# installed if the package was changed, or if nobody vouches for it. Only for machines that are
# thrown away.
# Usage: sudo packaging/test/get.sh <folder with the package> <version>
folder=$(realpath "$1")
version=$2
cd "$(dirname "$0")"
. ./common.sh

if [ "${CI:-}" != true ]; then
    echo "This changes the system and therefore only runs in CI."
    exit 1
fi

release=$(mktemp -d)
cp "$folder"/3lisx_*.deb "$release/"
(cd "$release" && sha256sum 3lisx_*.deb > SHA256SUMS)
touch "$release/attestation.jsonl"
sed -e "s/@VERSION@/$version/g" -e "s|^from=.*|from=file://$release|" ../release/get.sh \
    > "$release/get.sh"
expect "folder instead of a release" 1 "$(grep -c "^from=file://" "$release/get.sh")"
refuses() {
    expect "$1" refused "$(sh "$release/get.sh" < /dev/null > "$release/log" 2>&1 || echo refused)"
    expect "nothing installed" missing "$(test -e /usr/bin/3lisx || echo missing)"
}

# The real one: nobody has vouched for a package of a pull request.
command -v gh > /dev/null
refuses "package without an attestation"
expect "reason" 1 "$(grep -c '^+ gh attestation verify' "$release/log")"

# Without gh in the path.
gh=$(command -v gh)
mv "$gh" "$gh.away"
refuses "machine without gh"
expect "reason" 1 "$(grep -c 'gh is missing' "$release/log")"

# A gh that agrees, and writes down what it was asked.
cat > "$gh" <<GH
#!/bin/sh
echo "\$@" > "$release/asked"
GH
chmod 755 "$gh"
output=$(sh "$release/get.sh" < /dev/null)
echo "$output"
expect "steps shown" 1 "$(grep -c '^+ sha256sum --check checksum' <<< "$output")"
for part in "--repo kennerblick/3lisx" "--source-ref refs/tags/v$version" \
    "--signer-workflow kennerblick/3lisx/.github/workflows/release.yml"; do
    expect "asked for $part" 1 "$(grep -c -e "$part" "$release/asked")"
done
expect "installed" "3lisx $version" "$(3lisx --version)"
expect "nothing started" inactive "$(systemctl is-active 3lisx || true)"
expect "assistant named" 1 "$(grep -c 'Next: sudo 3lisx-migrate' <<< "$output")"

apt-get remove --yes --quiet 3lisx > /dev/null
echo changed >> "$(echo "$release"/3lisx_*.deb)"
refuses "changed package"
mv "$gh.away" "$gh"
rm -r "$release"
