#!/bin/sh
# Regenerates the cause-*.pem certificates (#15314): one shape per OpenSSL
# verification cause. Every leaf uses localhost-key.pem; the CA keys are
# throwaway and not kept. Run from this directory with OpenSSL 3.4 or newer.
set -eu
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
san="subjectAltName=DNS:localhost,IP:127.0.0.1"
ca_ext="basicConstraints=critical,CA:TRUE
keyUsage=critical,keyCertSign,cRLSign"
leaf_ext="$san
basicConstraints=critical,CA:FALSE"
printf '%s\n' "$ca_ext" > "$tmp/ca.ext"
printf '%s\n' "$leaf_ext" > "$tmp/leaf.ext"
new_ca() { # name subject
  openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes \
    -keyout "$tmp/$1.key" -out "cause-$1.pem" -subj "/CN=$2" -days 36500 \
    -addext "basicConstraints=critical,CA:TRUE" \
    -addext "keyUsage=critical,keyCertSign,cRLSign"
}
sign() { # csr issuer out ext [validity args...]
  csr=$1 issuer=$2 out=$3 ext=$4
  shift 4
  openssl x509 -req -in "$csr" -CA "cause-$issuer.pem" -CAkey "$tmp/$issuer.key" \
    -set_serial "0x$(openssl rand -hex 8)" -extfile "$ext" -out "$out" "$@"
}
new_ca ca "Perry Test Cause CA"
openssl req -new -key localhost-key.pem -subj /CN=localhost -out "$tmp/leaf.csr"
sign "$tmp/leaf.csr" ca cause-leaf.pem "$tmp/leaf.ext" -days 36500
sign "$tmp/leaf.csr" ca cause-leaf-expired.pem "$tmp/leaf.ext" \
  -not_before 20200101000000Z -not_after 20200201000000Z
openssl req -new -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes \
  -keyout "$tmp/intermediate.key" -subj "/CN=Perry Test Cause Intermediate" \
  -out "$tmp/intermediate.csr"
sign "$tmp/intermediate.csr" ca cause-intermediate.pem "$tmp/ca.ext" -days 36500
sign "$tmp/leaf.csr" intermediate cause-leaf-by-intermediate.pem "$tmp/leaf.ext" -days 36500
openssl req -x509 -key localhost-key.pem -out cause-self-signed-leaf.pem \
  -subj /CN=localhost -days 36500 -addext "$san" \
  -addext "basicConstraints=critical,CA:FALSE"
# Two issuers with one name and different keys: B is by the CA, A by a root
# that is not kept. Only the leaf's authority key identifier tells them apart.
new_ca other "Perry Test Cause Other CA"
for twin in a b; do
  openssl req -new -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes \
    -keyout "$tmp/twin-$twin.key" -subj "/CN=Perry Test Cause Twin" \
    -out "$tmp/twin-$twin.csr"
done
ids="subjectKeyIdentifier=hash
authorityKeyIdentifier=keyid:always"
printf '%s\n' "$ca_ext" "$ids" > "$tmp/twin.ext"
printf '%s\n' "$leaf_ext" "$ids" > "$tmp/twin-leaf.ext"
sign "$tmp/twin-a.csr" other cause-twin-a.pem "$tmp/twin.ext" -days 36500
sign "$tmp/twin-b.csr" ca cause-twin-b.pem "$tmp/twin.ext" -days 36500
sign "$tmp/leaf.csr" twin-b cause-leaf-by-twin-b.pem "$tmp/twin-leaf.ext" -days 36500
rm cause-other.pem
# A certificate that may only authenticate clients.
printf '%s\n' "$leaf_ext" "extendedKeyUsage=clientAuth" > "$tmp/client.ext"
sign "$tmp/leaf.csr" ca cause-leaf-client-only.pem "$tmp/client.ext" -days 36500
