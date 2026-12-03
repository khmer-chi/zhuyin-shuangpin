#!/bin/sh
# Test-only keys and certificates for test/api.mjs (committed on purpose; they protect nothing):
#   apple-*        a fake "Apple" chain: root (P-384) → intermediate (P-384, with Apple's WWDR
#                  marker OID) → leaf (P-256, with the App Store signing marker OID), so the
#                  server's StoreKit JWS check runs end to end. The server trusts apple-root only
#                  when DEV_LOGIN=1 and APPLE_TEST_ROOT is set (test/run.sh does that).
#   google-sa.pem  RSA key of a fake Play service account whose token_uri is the test's mock.
set -eu
cd "$(dirname "$0")/fixtures"
cat > ext.cnf <<'CNF'
[inter]
basicConstraints = critical,CA:true,pathlen:0
keyUsage = critical,keyCertSign,cRLSign
1.2.840.113635.100.6.2.1 = ASN1:NULL
[leaf]
basicConstraints = critical,CA:false
keyUsage = critical,digitalSignature
1.2.840.113635.100.6.11.1 = ASN1:NULL
CNF
openssl ecparam -name secp384r1 -genkey -noout -out apple-root.key
openssl ecparam -name secp384r1 -genkey -noout -out apple-inter.key
openssl ecparam -name prime256v1 -genkey -noout -out apple-leaf.key
openssl req -x509 -new -key apple-root.key -sha384 -days 7300 -subj "/CN=Test Root CA - G3/O=Test" \
  -addext "basicConstraints=critical,CA:true" -addext "keyUsage=critical,keyCertSign,cRLSign" -out apple-root.pem
openssl req -new -key apple-inter.key -subj "/CN=Test WWDR G6/O=Test" -out inter.csr
openssl x509 -req -in inter.csr -CA apple-root.pem -CAkey apple-root.key -CAcreateserial -sha384 -days 7000 \
  -extfile ext.cnf -extensions inter -out apple-inter.pem
openssl req -new -key apple-leaf.key -subj "/CN=Test StoreKit Signing/O=Test" -out leaf.csr
openssl x509 -req -in leaf.csr -CA apple-inter.pem -CAkey apple-inter.key -CAcreateserial -sha384 -days 6900 \
  -extfile ext.cnf -extensions leaf -out apple-leaf.pem
openssl pkcs8 -topk8 -nocrypt -in apple-leaf.key -out apple-leaf.p8
openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:2048 -out google-sa.pem
rm -f ext.cnf inter.csr leaf.csr ./*.srl apple-root.key apple-inter.key apple-leaf.key
echo "fixtures in $(pwd)"
