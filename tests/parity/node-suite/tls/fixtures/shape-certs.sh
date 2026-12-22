#!/bin/sh
# Regenerates the shape-*.pem certificates (#17559), whose parts the certificate
# object shows in every form Node has for them. The keys are not kept. Run from
# this directory with OpenSSL 3.4 or newer.
set -eu
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cat > "$tmp/config" <<'END'
[req]
distinguished_name=empty
string_mask=utf8only
[empty]
[names]
subjectAltName=@alternatives
basicConstraints=critical,CA:TRUE
authorityInfoAccess=OCSP;URI:http://ocsp.x/,caIssuers;URI:http://ca.x/1,caIssuers;URI:http://ca.x/2,OCSP;URI:http://ocsp2.x/
extendedKeyUsage=serverAuth,clientAuth,1.2.3.4
[alternatives]
DNS.1=a.example
DNS.2=x, DNS:smuggled.example
IP.1=10.0.0.1
IP.2=2001:db8::1
email.1=m@n.o
URI.1=https://u/v?q=1
RID.1=1.2.3.4
dirName.1=directory
otherName.1=1.2.3.4;UTF8:hey
[directory]
C=UK
O=My, Org
END
certificate() { # name subject serial key-options...
  name=$1 subject=$2 serial=$3
  shift 3
  openssl req -x509 -config "$tmp/config" -utf8 -nodes -keyout "$tmp/key" -days 36500 \
    -out "shape-$name.pem" -subj "$subject" -set_serial "$serial" "$@"
}
curve() { printf -- '-newkey ec -pkeyopt ec_paramgen_curve:%s' "$1"; }
certificate names "/C=ES/ST=Comunitat Valenciana/L=València/O=Perry/OU=One/OU=Two/CN=a.example/CN=b.example/emailAddress=a@b.c/serialNumber=77/2.5.4.97=VATES/DC=org/title=T/GN=G/SN=S/postalCode=46/street=s" \
  0x0a $(curve P-384) -extensions names
certificate ed25519 /CN=ed 0x7fee -newkey ed25519 -addext basicConstraints=CA:FALSE
certificate secp256k1 / 0x00ff $(curve secp256k1)
certificate p521 /CN=p521 1 $(curve P-521)
certificate rsa-exponent-3 /CN=e3 2 -newkey rsa:2047 -pkeyopt rsa_keygen_pubexp:3 \
  -addext basicConstraints=critical,CA:TRUE -addext keyUsage=digitalSignature
# Trusted as a server's own certificate, but it may not sign itself.
openssl req -x509 -config "$tmp/config" -key localhost-key.pem -days 36500 \
  -out shape-may-not-sign.pem -subj /CN=localhost -set_serial 3 \
  -addext subjectAltName=DNS:localhost -addext keyUsage=digitalSignature,keyEncipherment
