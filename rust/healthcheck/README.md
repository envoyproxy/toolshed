# healthcheck

A small, single-purpose health prober for containers that ship no shell,
`curl` or `nc`.

What "healthy" means is defined in a config file baked into the image, as
named checks built from probes and combined with `all`, `any` and `not`.

With a check `live` of three probes:

```console
$ healthcheck live
live > all: ok
  process exe=/usr/local/bin/envoy: ok
  file /run/envoy/health.sock type=socket: ok
  http unix:/run/envoy/health.sock /ready: ok
$ echo $?
0
```

## Usage

```
healthcheck [OPTIONS] <CHECK>    run CHECK
healthcheck [OPTIONS] list       list configured checks

-c, --config <PATH>    config file [default: /etc/healthcheck.yaml]
-q, --quiet            no report, exit code only (with `list`: only check
                       that the config loads)
-h, --help
-V, --version
```

Exit codes are `0` healthy, `1` unhealthy and `3` for a usage or config error
(Docker reserves `2`).

A usage or config error is said on stderr, `-q` or not.

Each line of the report says `ok`, `FAIL` or `ERROR`, and for the last two
why. `FAIL` is a probe that
looked and found the answer to be no. `ERROR` is one that could not tell: it
ran out of time, was not permitted to look, and so on. Both are unhealthy,
but `not` only passes over a `FAIL`: not knowing whether something is so is
not knowing that it is not.

A check runs once and reports what it found. How often to run it, and how many
failures to tolerate, is left to whatever is doing the waiting:

```yaml
services:
  envoy:
    healthcheck:
      test: ["CMD", "/usr/local/bin/healthcheck", "ready"]
      interval: 5s
      start_period: 30s
      start_interval: 500ms
  app:
    depends_on:
      envoy: {condition: service_healthy}
```

## Config

```yaml
# Let tcp/http/tls probes connect anywhere, not only to addresses where
# something in this container is listening. Off by default.
allow_remote: false

# Time allowed for each probe, unless it sets its own beside it. Defaults
# to 1s, and is at most 1h: `250ms`, `1.5s`, `2m`, `1h`, or a number of
# seconds.
timeout: 1s

checks:
  started:
    process: {exe: /usr/local/bin/envoy}

  ready:
    all:
      - check: started
      - file: {path: /run/envoy/health.sock, type: socket}
      - http: {unix: /run/envoy/health.sock, path: /ready}
      - any:
          - tcp: {port: 10000}
          - tcp: {port: 10001}
      - listening: {udp: 10000, address: 10.0.0.5}

  upstreams:
    all:
      - check: ready
      - http: {unix: /run/envoy/health.sock, path: /ready/upstreams, status: [200, 204]}
        timeout: 3s
      - not:
          file: {path: /run/envoy/draining}
```

Every node is a mapping with exactly one of the keys below.

| Key | Passes when |
| --- | --- |
| `all: [...]` | every child passes |
| `any: [...]` | at least `min` children pass (`min` is a sibling key, default 1) |
| `not: {...}` | the child fails |
| `check: <name>` | the named check passes |
| `process` | a process matches every given field: `exe`, `name`, `cmdline` (substring), `pidfile`, `uid` |
| `file` | `path` exists, with optional `type` (`file`, `dir`, `socket`, `fifo`, `symlink`), `non_empty`, `max_age`; or is absent with `exists: false` |
| `tcp` | `host` (default `127.0.0.1`) accepts a connection on `port` |
| `unix` | the socket at `path` accepts a connection; `@name` is an abstract socket |
| `http` | a `GET` (or `method: HEAD`) of `path` (default `/`) over `unix`, or `host` (default `127.0.0.1`) and `port`, returns `status` (a code or list, default 200) and, if set, a body containing `body_contains`; `authority` and `headers` set request headers. With `websocket: true` it asks to upgrade instead, and passes when the server completes the handshake |
| `tls` | a TLS handshake completes with `host` (default `127.0.0.1`) on `port`, and the certificate verifies; `server_name`, `ca` and `allow_untrusted` as below |
| `listening` | something is listening on the `tcp` or `udp` port, at `address` if given, or on the `unix` socket path (for datagram sockets: bound, with no peer set). Nothing is connected to or sent. A socket bound to an interface (`SO_BINDTODEVICE`, or an IPv6 address of a link) is an `ERROR` when asked for at an `address` |

`tcp` and `http` test that a listener answers; `listening` only that it is
there, which is all that can be said for UDP without knowing the protocol.

Paths (`path`, `exe`, `pidfile`, `unix`, `ca`) have to be absolute. A `file`
path ending in `/` is only for `type: dir`, and `non_empty` only for a
regular file.

A probe can also set `timeout`, beside it. Probes are run up to 32 at a
time, so a check of fewer takes as long as its slowest. A check that is
referenced more than once is still evaluated once per run.

`host` is a name, or an address written plainly (`127.0.0.1`, `::1`): not
the unspecified address, an IPv6 address of a link, or a number that only
the resolver would take for an address (`127.1`).

An `http` response is read strictly, and up to 64KiB of it. One whose
status line or headers are not well formed, or do not say where its body
ends in a way that can be read (a length that is not one, or a transfer
coding other than `chunked` alone), is an `ERROR`, whatever its status and
whether or not the body is looked at. The body
itself is read only for `body_contains`. `status` codes are `101` or
`200` to `599`. `body_contains` is at most 4096 bytes, and is looked for once
the whole body has arrived, as the response says where it ends: a body cut
short, or sent compressed, is an `ERROR`. `path` is sent as written, so
anything not allowed in a URL path or query has to be percent-encoded.
`headers` cannot set `Host` (use `authority`), `Upgrade` (use `websocket`),
anything that promises a request body, or with `body_contains` an
`Accept-Encoding` other than `identity`.

A `process` matched by `cmdline` and found only among what ran the check
itself (a shell, say, with the check's arguments on its own command line) is
an `ERROR`: that may be the process and may only look like it. Give `exe`
as well to have it told apart.

The config is YAML, of at most 1MiB and 100000 values (and 1MiB of text in
them, counting each use of an anchor for all it stands for), without tags, keys that are not text, or
keys repeated. A check cannot be named `list` or begin with a
dash, and checks can refer to one another at most 64 deep.

Any process can call itself what it likes, so a `process` matched only by
`name` or `cmdline` can be imitated by another. `exe` and `uid` cannot be
chosen so freely: use them where that matters. `exe` can only be read of a
process run by the same user as the check, or where the check has
`CAP_SYS_PTRACE`, which root in a container usually does not: of any other
process it is an `ERROR`. A health check run as the user the service runs
as, which is what Docker does by default, can read it.

### TLS

TLS needs the `healthcheck-tls` binary. The plain one refuses a config that
asks for it.

```yaml
- http: {port: 8443, path: /ready, tls: true}
- http: {port: 8443, tls: {server_name: example.org}, websocket: true}
- http: {port: 8443, tls: {ca: /etc/certs/ca.pem}}
- http: {port: 8443, tls: {allow_untrusted: true}}
- tls: {port: 8443, server_name: example.org}
```

The server's certificate is verified against the system's trusted
certificates (the first of the usual bundles under `/etc/ssl` or `/etc/pki`
to hold any; `SSL_CERT_FILE` and the like are ignored), or those in the PEM
file `ca` (at most 16MiB), and has to be valid for the name the probe
connects to: `host`, or `server_name` when the certificate is for another
name, as it usually is for a probe of `127.0.0.1`. Left to itself that
default asks for a certificate naming the address `127.0.0.1`, and a probe
over `unix` for one naming `localhost`.

`allow_untrusted: true` accepts a certificate whoever issued it and
whatever name it is for. The server still has to prove it holds the
certificate's key, and the exchange is still encrypted, but it says nothing
about who answered.

A certificate that cannot be judged, being signed in a way or of a kind
this build has no support for, is an `ERROR`, not a `FAIL`.

Client certificates are not supported. A server that asks for one may
complete the handshake and only then refuse, so `tls` alone can pass against
it: `http` with `tls` will not.

## What it will not do

The prober is meant to be useless to anyone who gets to run it.

- Targets come only from the config. Nothing on the command line names a
  host, port, path or URL, and the environment is discarded as it starts.
- Unless run as root, the config is refused if the calling user owns it or is
  permitted to write it, or if it is writable by anyone at all. A read-only
  mount does not change that. Nor is one read from a FUSE filesystem, where
  a file is whatever a program says it is.
- No config is read from `/proc`, whoever asks.
- `tcp`, `http` and `tls` only connect to an address of the container's own on
  which something is listening, unless the config sets `allow_remote`. They
  cannot be pointed outside it.
- Nothing read from a target is printed: output is the pass/fail tree and, for
  `http`, the status code.
- What is wrong with a config is said by place (a line and column, or the
  check counted from the first as written), never by quoting
  a name or a value from it, so `-c` cannot be used to read a file that is
  not one.
- There is no `exec` probe, no request body and no redirects.

## Envoy

Envoy's own `/ready` lives on the admin interface. A listener bound to a unix
socket with the health check filter gives the same signal without it, and the
listener only accepts once Envoy has initialized:

```yaml
- name: health
  address: {pipe: {path: /run/envoy/health.sock}}
  filter_chains:
  - filters:
    - name: envoy.filters.network.http_connection_manager
      typed_config:
        "@type": type.googleapis.com/envoy.extensions.filters.network.http_connection_manager.v3.HttpConnectionManager
        stat_prefix: health
        route_config:
          virtual_hosts:
          - name: health
            domains: ["*"]
            routes:
            - match: {prefix: /}
              direct_response: {status: 404}
        http_filters:
        - name: ready
          typed_config:
            "@type": type.googleapis.com/envoy.extensions.filters.http.health_check.v3.HealthCheck
            pass_through_mode: false
            headers: [{name: ":path", string_match: {exact: /ready}}]
        - name: upstreams
          typed_config:
            "@type": type.googleapis.com/envoy.extensions.filters.http.health_check.v3.HealthCheck
            pass_through_mode: false
            headers: [{name: ":path", string_match: {exact: /ready/upstreams}}]
            cluster_min_healthy_percentages: {some_cluster: {value: 100}}
        - name: envoy.filters.http.router
          typed_config: {"@type": type.googleapis.com/envoy.extensions.filters.http.router.v3.Router}
```

With dynamic config, set `initial_fetch_timeout: 0s` on the xDS sources if
"accepting" has to mean "config received": by default Envoy goes live without
it after 15s.

All of this is about someone who can run `healthcheck` and nothing else. It
does not hold against someone who can also run programs of their own, create
user namespaces, or set the environment the dynamic loader reads before any
program starts (`LD_PRELOAD` and the like): they need no help from it.

## Requirements

- Linux, with `/proc`.
- For `listening`, and for `tcp`, `http` and `tls` unless `allow_remote` is
  set: the kernel's socket diagnostics (`sock_diag`, what `ss` uses). Where a
  sandbox withholds them those probes report `ERROR`.
- glibc no older than that of the system the binary was built on. The
  published binaries are built on Ubuntu 22.04 (glibc 2.35).

## Building

The released binary links glibc dynamically and libgcc statically, so it runs
in images that have nothing but glibc (`distroless/base-nossl`). It is built
against a standard library rebuilt for size, which roughly halves it:

```console
$ mkdir -p /tmp/libgcc
$ ln -sf "$(gcc -print-file-name=libgcc_eh.a)" /tmp/libgcc/libgcc_s.a
$ rustup component add rust-src
$ export RUSTFLAGS="-L native=/tmp/libgcc"
$ export RUSTC_BOOTSTRAP=1
$ export CARGO_PROFILE_RELEASE_OPT_LEVEL=z
$ export CARGO_PROFILE_RELEASE_LTO=fat
$ export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1
$ export CARGO_PROFILE_RELEASE_PANIC=abort
$ export CARGO_PROFILE_RELEASE_STRIP=symbols
$ cargo build --release -p toolshed-healthcheck --target x86_64-unknown-linux-gnu \
    -Z build-std=std,panic_abort -Z build-std-features=optimize_for_size
```

`RUSTC_BOOTSTRAP` lets the stable toolchain accept the unstable `-Z build-std`
flags. Add `--features tls` for `healthcheck-tls`. A plain `cargo build --release` works too, and gives a larger binary
that also needs `libgcc_s.so.1`.
