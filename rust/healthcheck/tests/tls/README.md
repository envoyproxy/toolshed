Certificates for the TLS tests. Nothing here is used outside them.

- `ca.pem`: a throwaway CA. Its key was discarded once `cert.pem` was signed.
- `cert.pem`, `key.pem`: a server certificate for `localhost` and `127.0.0.1`
  issued by that CA, and its key.

Both are valid for 100 years. To regenerate:

```console
$ openssl ecparam -name prime256v1 -genkey -noout -out ca.key
$ openssl req -x509 -new -key ca.key -days 36500 -subj "/CN=healthcheck test CA" \
    -addext "basicConstraints=critical,CA:TRUE" -addext "keyUsage=critical,keyCertSign" -out ca.pem
$ openssl ecparam -name prime256v1 -genkey -noout | openssl pkcs8 -topk8 -nocrypt -out key.pem
$ openssl req -new -key key.pem -subj "/CN=localhost" -out leaf.csr
$ printf 'subjectAltName=DNS:localhost,IP:127.0.0.1\nbasicConstraints=CA:FALSE\nkeyUsage=critical,digitalSignature\nextendedKeyUsage=serverAuth\n' > ext.cnf
$ openssl x509 -req -in leaf.csr -CA ca.pem -CAkey ca.key -CAcreateserial -days 36500 -extfile ext.cnf -out cert.pem
$ rm ca.key leaf.csr ext.cnf ca.srl
```
