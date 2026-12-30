#!/bin/bash
# Makes certs.pem: every certificate that x509/check-issued-by-key-kind.ts
# reads, in its order. Needs OpenSSL 3.5 or later. checkIssued() reads no dates.
set -euo pipefail
out=$(cd "$(dirname "$0")" && pwd)/certs.pem
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
cat > ext.cnf <<'CNF'
[req]
distinguished_name=dn
[dn]
[none]
subjectKeyIdentifier=none
authorityKeyIdentifier=none
[ca]
basicConstraints=critical,CA:TRUE
subjectKeyIdentifier=none
authorityKeyIdentifier=none
[names_issuer]
authorityKeyIdentifier=issuer:always
CNF
key() { openssl genpkey -out "$1.key" "${@:2}" 2>/dev/null; }
key rsa -algorithm RSA -pkeyopt rsa_keygen_bits:2048
key pss -algorithm RSA-PSS -pkeyopt rsa_keygen_bits:2048
openssl dsaparam -genkey -noout -out dsa.key 2048 2>/dev/null
key ec -algorithm EC -pkeyopt ec_paramgen_curve:P-256
key ed -algorithm ed25519
key ml -algorithm ML-DSA-44
key leaf -algorithm EC -pkeyopt ec_paramgen_curve:P-256
ca() { openssl req -x509 -new -key "$1.key" -subj "$2" -days 36500 -config ext.cnf -extensions ca -out "$3.crt" "${@:4}"; }
openssl req -new -key leaf.key -subj /CN=leaf -config ext.cnf -out leaf.csr
sign() { openssl x509 -req -in "$1.csr" -CA "$2.crt" -CAkey "$3.key" -set_serial "$4" -days 36500 -extfile ext.cnf -extensions "$5" -out "$6.crt" "${@:7}" 2>/dev/null; }
for kind in rsa pss dsa ec ed ml; do
  ca $kind /CN=Same $kind
  sign leaf $kind $kind 9 none leaf-$kind
done
sign leaf pss pss 9 none leaf-pss
sign leaf rsa rsa 9 none leaf-rsa-by-pss -sigopt rsa_padding_mode:pss
for kind in rsa dsa ec; do sign leaf $kind $kind 9 none leaf-$kind-sha3 -sha3-256; done
# One key and serial number under two roots: the authority key identifier of the
# leaf names the issuer of the first.
key mid -algorithm EC -pkeyopt ec_paramgen_curve:P-256
openssl req -new -key mid.key -subj /CN=Mid -config ext.cnf -out mid.csr
for root in a b; do ca ec "/CN=Root ${root}" root-$root; sign mid root-$root ec 77 ca mid-$root; done
sign leaf mid-a mid 99 names_issuer leaf-mid
cat {rsa,pss,dsa,ec,ed,ml}.crt mid-{a,b}.crt leaf-{rsa,rsa-sha3,pss,rsa-by-pss,dsa,dsa-sha3,ec,ec-sha3,ed,ml,mid}.crt > "$out"
