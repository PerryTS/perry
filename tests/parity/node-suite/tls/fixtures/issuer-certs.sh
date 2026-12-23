#!/bin/sh
# Regenerates the issuer-*.pem certificates (#17559): CAs that name themselves in
# another way than the certificates they issued, CAs with a key of another kind,
# and a decoy that has the name of an issuer but not its key. The CA keys are not
# kept. Run from this directory with OpenSSL 3.4 or newer.
set -eu
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
config() { printf '[req]\ndistinguished_name=empty\nstring_mask=%s\n[empty]\n' "$1" > "$tmp/$2"; }
config utf8only utf8
config MASK:0x2 printable
echo subjectAltName=DNS:localhost > "$tmp/leaf-extensions"
printf 'basicConstraints=critical,CA:TRUE\nkeyUsage=keyCertSign\nsubjectKeyIdentifier=none\nauthorityKeyIdentifier=none\n' > "$tmp/ca-extensions"
root() { # file key config subject
  openssl req -x509 -new -key "$tmp/$2" -config "$tmp/$3" -utf8 -subj "$4" -days 36500 \
    -addext basicConstraints=critical,CA:TRUE -addext keyUsage=keyCertSign -out "issuer-$1.pem"
}
issue() { # file key subject ca ca-key extensions
  openssl req -new -key "$2" -config "$tmp/utf8" -utf8 -subj "$3" -out "$tmp/request"
  openssl x509 -req -in "$tmp/request" -CA "issuer-$4.pem" -CAkey "$tmp/$5" -days 36500 \
    -set_serial 7 -extfile "$tmp/$6-extensions" -out "issuer-$1.pem"
}
curve() { openssl ecparam -name "$1" -genkey -noout -out "$tmp/$2"; }

curve prime256v1 name-key
root name name-key printable "/O=Perry  Test/CN=Name CA"
root name-utf8 name-key utf8 "/O=Perry  Test/CN=Name CA"
root name-other-case name-key utf8 "/O=perry test/CN=NAME ca "
issue leaf-name localhost-key.pem /CN=localhost name name-key leaf
openssl genpkey -algorithm RSA-PSS -pkeyopt rsa_keygen_bits:2048 -out "$tmp/pss-key"
root pss pss-key utf8 "/CN=PSS CA"
issue leaf-pss localhost-key.pem /CN=localhost pss pss-key leaf
curve brainpoolP256r1 brainpool-key
root brainpool brainpool-key utf8 "/CN=Brainpool CA"
issue leaf-brainpool localhost-key.pem /CN=localhost brainpool brainpool-key leaf

# Two CAs of one name; only the key of the second issued the leaf. A third has
# that key too, but an end-entity certificate of another CA issued it.
curve prime256v1 root-key
curve prime256v1 middle-key
curve prime256v1 decoy-key
root root root-key utf8 "/CN=Root CA"
issue middle "$tmp/middle-key" "/CN=Middle CA" root root-key ca
root pinned decoy-key utf8 "/CN=Pinned CA"
issue decoy "$tmp/decoy-key" "/CN=Middle CA" pinned decoy-key ca
issue leaf-middle localhost-key.pem /CN=localhost middle middle-key leaf
curve prime256v1 entity-key
issue entity "$tmp/entity-key" "/CN=An entity" pinned decoy-key leaf
issue by-entity "$tmp/middle-key" "/CN=Middle CA" entity entity-key ca

# A root that expired and its renewal: one name and one key.
curve prime256v1 renewed-key
renewal() { # file from to
  openssl req -x509 -new -key "$tmp/renewed-key" -config "$tmp/utf8" -subj "/CN=Renewed CA" \
    -not_before "$2" -not_after "$3" \
    -addext basicConstraints=critical,CA:TRUE -addext keyUsage=keyCertSign -out "issuer-$1.pem"
}
renewal expired 20200101000000Z 20210101000000Z
renewal renewed 20210101000000Z 21000101000000Z
issue leaf-renewed localhost-key.pem /CN=localhost renewed renewed-key leaf
