#!/bin/sh
# Regenerates the TLS test fixtures here: a test root (tls-root.pem), a localhost leaf
# (tls-localhost.pem, tls-localhost.key) and the fixture web's leaf (tls-fixture-web.pem,
# tls-fixture-web.key: *.fixture.test plus the registry hosts the hae-fixture-web mocks
# serve; a new mock host is added to FIXTURE_HOSTS below). The root's key is discarded. macOS rejects a leaf
# valid for more than 825 days, so the leaf expires; rerun this when the tests fail on expiry.
#
# 0.3.1 GT0 (the forge host rule): `make-tls.sh forge` regenerates only the forge files, so the
# files above keep their bytes: a second root (tls-root2.pem) with its localhost leaf
# (tls-localhost-root2.pem/.key), an expired localhost leaf under that root
# (tls-localhost-expired.pem/.key; the first root's key is discarded, so it cannot sign one), and a
# self-signed localhost certificate with CA:TRUE (tls-localhost-selfsigned.pem/.key: what a server's
# own `openssl req -x509` makes, refused as a leaf by webpki). Needs OpenSSL 3.4 or newer
# (`-not_before`).
set -eu
cd "$(dirname "$0")"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
leafext='basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\nextendedKeyUsage=serverAuth\nsubjectAltName=DNS:localhost,IP:127.0.0.1\n'

forge() {
  openssl ecparam -name prime256v1 -genkey -noout -out "$tmp/ca2.key"
  openssl req -x509 -new -key "$tmp/ca2.key" -sha256 -days 3650 -subj "/CN=hae second test root" \
    -addext "basicConstraints=critical,CA:TRUE" -addext "keyUsage=critical,keyCertSign,cRLSign" \
    -out tls-root2.pem
  printf "$leafext" > "$tmp/ext2"
  for leaf in root2 expired; do
    openssl ecparam -name prime256v1 -genkey -noout | openssl pkcs8 -topk8 -nocrypt -out "tls-localhost-$leaf.key"
    openssl req -new -key "tls-localhost-$leaf.key" -subj "/CN=localhost" -out "$tmp/$leaf.csr"
  done
  openssl x509 -req -in "$tmp/root2.csr" -CA tls-root2.pem -CAkey "$tmp/ca2.key" -CAserial "$tmp/serial2" \
    -CAcreateserial -days 825 -sha256 -extfile "$tmp/ext2" -out tls-localhost-root2.pem
  openssl x509 -req -in "$tmp/expired.csr" -CA tls-root2.pem -CAkey "$tmp/ca2.key" -CAserial "$tmp/serial2" \
    -not_before 20200101000000Z -not_after 20200201000000Z -sha256 -extfile "$tmp/ext2" \
    -out tls-localhost-expired.pem
  openssl ecparam -name prime256v1 -genkey -noout | openssl pkcs8 -topk8 -nocrypt -out tls-localhost-selfsigned.key
  openssl req -x509 -new -key tls-localhost-selfsigned.key -sha256 -days 825 -subj "/CN=localhost" \
    -addext "basicConstraints=critical,CA:TRUE" -addext "subjectAltName=DNS:localhost,IP:127.0.0.1" \
    -out tls-localhost-selfsigned.pem
}

if [ "${1:-}" = forge ]; then
  forge
  exit 0
fi
openssl ecparam -name prime256v1 -genkey -noout -out "$tmp/ca.key"
openssl req -x509 -new -key "$tmp/ca.key" -sha256 -days 3650 -subj "/CN=hae test root" \
  -addext "basicConstraints=critical,CA:TRUE" -addext "keyUsage=critical,keyCertSign,cRLSign" \
  -out tls-root.pem
openssl ecparam -name prime256v1 -genkey -noout | openssl pkcs8 -topk8 -nocrypt -out tls-localhost.key
openssl req -new -key tls-localhost.key -subj "/CN=localhost" -out "$tmp/leaf.csr"
printf 'basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\nextendedKeyUsage=serverAuth\nsubjectAltName=DNS:localhost,IP:127.0.0.1\n' > "$tmp/ext"
openssl x509 -req -in "$tmp/leaf.csr" -CA tls-root.pem -CAkey "$tmp/ca.key" -CAserial "$tmp/serial" \
  -CAcreateserial -days 825 -sha256 -extfile "$tmp/ext" -out tls-localhost.pem

# hae-fixture-web (web engine §5.1): keep in step with crates/hae-fixture-web/src/hosts/mod.rs.
FIXTURE_HOSTS="*.fixture.test www.traps.fixture.test www.docs.fixture.test \
  en.wikipedia.org de.wikipedia.org en.wiktionary.org en.wikinews.org www.wikidata.org wiki.archlinux.org \
  developer.mozilla.org api.github.com github.com crates.io registry.npmjs.org www.npmjs.com pypi.org \
  rubygems.org azuresearch-usnc.nuget.org www.nuget.org packagist.org hex.pm pub.dev hub.docker.com \
  formulae.brew.sh huggingface.co services.nvd.nist.gov nvd.nist.gov api.osv.dev osv.dev \
  api.stackexchange.com stackoverflow.com hn.algolia.com news.ycombinator.com export.arxiv.org arxiv.org \
  api.crossref.org api.openalex.org www.ebi.ac.uk europepmc.org archive.org datatracker.ietf.org \
  www.rfc-editor.org www.gov.uk docs.rs"
san=$(for h in $FIXTURE_HOSTS; do printf 'DNS:%s,' "$h"; done)
openssl ecparam -name prime256v1 -genkey -noout | openssl pkcs8 -topk8 -nocrypt -out tls-fixture-web.key
openssl req -new -key tls-fixture-web.key -subj "/CN=fixture.test" -out "$tmp/web.csr"
printf 'basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\nextendedKeyUsage=serverAuth\nsubjectAltName=%s\n' "${san%,}" > "$tmp/webext"
openssl x509 -req -in "$tmp/web.csr" -CA tls-root.pem -CAkey "$tmp/ca.key" -CAserial "$tmp/serial" \
  -days 825 -sha256 -extfile "$tmp/webext" -out tls-fixture-web.pem

forge
