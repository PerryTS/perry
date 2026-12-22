#!/bin/sh
# Regenerates the strict-*.pem bundles (#17559): extensions OpenSSL cannot read,
# a CA that changed its key, and wildcards in the Common Name. Every leaf uses
# localhost-key.pem; the CA keys are throwaway and not kept. Run from this
# directory with OpenSSL 3.4 or newer.
set -eu
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
out=$PWD
key() { openssl ecparam -genkey -name prime256v1 -noout -out "$tmp/$1.key"; }
issue() { # name key subject issuer extensions
  printf '%s\n' "$5" > "$tmp/ext"
  openssl req -new -key "$2" -subj "$3" -out "$tmp/csr"
  openssl x509 -req -in "$tmp/csr" -CA "$tmp/$4.pem" -CAkey "$tmp/$4.key" -days 36500 \
    -set_serial "0x$(openssl rand -hex 8)" -extfile "$tmp/ext" -out "$tmp/$1.pem" 2>/dev/null
}
root() { # name subject extensions...
  name=$1 subject=$2
  shift 2
  key "$name"
  openssl req -x509 -config /dev/null -key "$tmp/$name.key" -days 36500 -subj "$subject" -out "$tmp/$name.pem" "$@"
}
bundle() { # name certificates...
  name=$1
  shift
  for part in "$@"; do cat "$tmp/$part.pem"; done > "$out/strict-$name.pem"
}
ca="basicConstraints=critical,CA:TRUE"
signs="keyUsage=critical,keyCertSign,cRLSign"
san="subjectAltName=DNS:localhost,IP:127.0.0.1"

root root "/CN=Perry Test Strict CA" -addext "$ca" -addext "$signs"
key middle
middle="/CN=Perry Test Strict Intermediate"
issue middle "$tmp/middle.key" "$middle" root "$ca
$signs"
issue leaf localhost-key.pem /CN=localhost middle "$san"
bundle root root
bundle middle middle
bundle leaf leaf

# RFC 5280 does not limit a path length, and nor does OpenSSL.
root long-path "/CN=Perry Test Long Path CA" -addext "$ca,pathlen:1000" -addext "$signs"
issue leaf-long-path localhost-key.pem /CN=localhost long-path "$san"
bundle long-path long-path
bundle leaf-long-path leaf-long-path

# The same intermediate and the same leaf with an extension OpenSSL cannot read.
bad() { # name extension
  issue "middle-$1" "$tmp/middle.key" "$middle" root "$2"
  bundle "middle-$1" "middle-$1"
}
bad key-usage "$ca
keyUsage=DER:05:00"
bad constraints "$signs
basicConstraints=critical,DER:05:00"
bad extended-usage "$ca
$signs
extendedKeyUsage=DER:05:00"
bad key-id "$ca
$signs
subjectKeyIdentifier=DER:05:00"
bad authority "$ca
$signs
authorityKeyIdentifier=DER:05:00"
bad names "$ca
$signs
nameConstraints=DER:05:00"
for name in key-usage:keyUsage extended-usage:extendedKeyUsage key-id:subjectKeyIdentifier \
  authority:authorityKeyIdentifier constraints:basicConstraints; do
  issue "leaf-${name%:*}" localhost-key.pem /CN=localhost middle "$san
${name#*:}=DER:05:00"
  bundle "leaf-${name%:*}" "leaf-${name%:*}"
done
issue leaf-alternatives localhost-key.pem /CN=localhost middle "subjectAltName=DER:05:00"
bundle leaf-alternatives leaf-alternatives

# A CA that changed its key: the old key signs a certificate for the new one,
# under the one name. With and without key identifiers to tell them apart.
for ids in with without; do
  if [ $ids = with ]; then
    own="subjectKeyIdentifier=hash" by="authorityKeyIdentifier=keyid"
  else
    own="subjectKeyIdentifier=none" by="authorityKeyIdentifier=none"
  fi
  root "old-$ids" "/CN=Perry Test Rollover CA" -addext "$ca" -addext "$signs" -addext "$own" -addext "$by"
  key "new-$ids"
  issue "new-$ids" "$tmp/new-$ids.key" "/CN=Perry Test Rollover CA" "old-$ids" "$ca
$signs
$own
$by"
  issue "rollover-$ids" localhost-key.pem /CN=localhost "new-$ids" "$san
$own
$by"
  bundle "old-$ids" "old-$ids"
  bundle "new-$ids" "new-$ids"
  bundle "rollover-$ids" "rollover-$ids"
done
# The old key is of another kind than the new one, so the certificate cannot
# have signed itself.
openssl req -x509 -config /dev/null -newkey rsa:2048 -nodes -keyout "$tmp/old-rsa.key" -days 36500 \
  -subj "/CN=Perry Test Rollover CA" -out "$tmp/old-rsa.pem" -addext "$ca" -addext "$signs" \
  -addext subjectKeyIdentifier=none -addext authorityKeyIdentifier=none
key new-rsa
issue new-rsa "$tmp/new-rsa.key" "/CN=Perry Test Rollover CA" old-rsa "$ca
$signs
subjectKeyIdentifier=none
authorityKeyIdentifier=none"
issue rollover-rsa localhost-key.pem /CN=localhost new-rsa "$san
subjectKeyIdentifier=none
authorityKeyIdentifier=none"
for part in old new rollover; do bundle "$part-rsa" "$part-rsa"; done

# Leaves whose only name is the Common Name, or a DNS name, in this order.
: > "$out/strict-common-names.pem"
: > "$out/strict-dns-names.pem"
for name in '*.com' '*.example.com' 'a*.example.com' '*a.example.com' 'a.*.com' '*' '*.' \
  'example.com.' 'A.EXAMPLE.com' '*.EXAMPLE.com' 'xn--*.example.com' '*.*.com' '.example.com' \
  '*.example.com.' ' a.example.com' 'a..com' '**.example.com' 'a.example.com..' '*.example.com..'; do
  issue name localhost-key.pem "/CN=$name" root "basicConstraints=CA:FALSE"
  cat "$tmp/name.pem" >> "$out/strict-common-names.pem"
  issue name localhost-key.pem "/CN=unused" root "subjectAltName=DNS:$name"
  cat "$tmp/name.pem" >> "$out/strict-dns-names.pem"
done
