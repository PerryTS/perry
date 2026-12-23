#!/bin/sh
# Regenerates the trust-*.pem certificates (#17559): shapes that OpenSSL and
# webpki judge differently. Every leaf uses localhost-key.pem and every
# intermediate one key and name, so one leaf is by all of them; the CA keys are
# throwaway and not kept. Run from this directory with OpenSSL 3.4 or newer.
set -eu
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
san="subjectAltName=DNS:localhost,IP:127.0.0.1"
new_key() { # name subject
  openssl req -new -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes \
    -keyout "$tmp/$1.key" -subj "/CN=$2" -out "$tmp/$1.csr"
}
sign() { # csr issuer out extensions [validity args...]
  csr=$1 issuer=$2 out=$3
  printf '%s\n' "$4" > "$tmp/ext"
  shift 4
  [ $# -gt 0 ] || set -- -days 36500
  openssl x509 -req -in "$tmp/$csr.csr" -CA "trust-$issuer.pem" -CAkey "$tmp/$issuer.key" \
    -set_serial "${serial:-0x$(openssl rand -hex 8)}" -extfile "$tmp/ext" -out "trust-$out.pem" "$@"
}
ca_ext="basicConstraints=critical,CA:TRUE
keyUsage=critical,keyCertSign,cRLSign"
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes \
  -keyout "$tmp/ca.key" -out trust-ca.pem -subj "/CN=Perry Test Trust CA" -days 36500 \
  -addext "basicConstraints=critical,CA:TRUE" -addext "keyUsage=critical,keyCertSign,cRLSign"
new_key intermediate "Perry Test Trust Intermediate"
sign intermediate ca intermediate "$ca_ext"
sign intermediate ca intermediate-expired "$ca_ext" \
  -not_before 20200101000000Z -not_after 20200201000000Z
sign intermediate ca intermediate-no-sign "basicConstraints=critical,CA:TRUE
keyUsage=critical,cRLSign"
openssl req -new -key localhost-key.pem -subj /CN=localhost -out "$tmp/leaf.csr"
sign leaf intermediate leaf-by-intermediate "$san"
sign leaf ca leaf-cn-only "basicConstraints=critical,CA:FALSE"
sign leaf ca leaf-ca "$san
basicConstraints=critical,CA:TRUE"
sign leaf ca leaf-ca-only-signs "$san
$ca_ext"
openssl req -x509v1 -key localhost-key.pem -subj /CN=localhost -days 36500 \
  -CA trust-ca.pem -CAkey "$tmp/ca.key" -out trust-leaf-v1.pem
# OpenSSL writes this one and reports that it cannot read it back.
openssl req -x509 -key localhost-key.pem -subj /CN=localhost -days 36500 \
  -addext "$san" -addext "basicConstraints=critical,CA:TRUE" \
  -addext "keyUsage=DER:05:00" -out trust-leaf-unreadable-usage.pem
# RFC 5280 allows a serial number 20 bytes; OpenSSL does not limit it.
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes \
  -keyout "$tmp/ca-long-serial.key" -out trust-ca-long-serial.pem -days 36500 \
  -subj "/CN=Perry Test Long Serial CA" -set_serial "0x$(printf '7f%.0s' $(seq 28))" \
  -addext "basicConstraints=critical,CA:TRUE" -addext "keyUsage=critical,keyCertSign,cRLSign"
serial=0x$(printf '6f%.0s' $(seq 28))
sign leaf ca-long-serial leaf-long-serial "$san"
# trust-ca.pem with a letter in its first date.
openssl x509 -in trust-ca.pem -outform DER | perl -0777 -pe 's/\x17\x0d./\x17\x0dx/s' > "$tmp/der"
{ echo "-----BEGIN CERTIFICATE-----"; openssl base64 -in "$tmp/der"
  echo "-----END CERTIFICATE-----"; } > trust-ca-unreadable-dates.pem
