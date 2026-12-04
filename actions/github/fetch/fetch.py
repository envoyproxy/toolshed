#!/usr/bin/env python3
"""Fetch what is asked for from the GitHub API.

Reads a JSON list of requests and writes a JSON object of what GitHub returned for each, by `id`.

A REST request is `{id, path, params, paged}`. Without `paged` what is written is the response.
With it every page is fetched and their items written: `paged` is the key of the list in a page,
or `true` where a page is the list. There is another page for as long as GitHub says where it is.

A GraphQL request is `{id, query, variables, connection}`. Without `connection` what is written
is the response's data. With it the query is one which takes a `$cursor` and asks for the
`pageInfo { hasNextPage endCursor }` of a connection, `connection` is the path to that in the
data, and what is written is the connection's nodes from every page. A path which leads nowhere,
eg to a ref which does not exist, has no nodes.

Nothing is worked out here: what to ask for, and what to make of it, is for whatever calls this.
What is here is what talking to GitHub takes: paging, rate limits, timeouts and retries.

The token goes with every request, so they only go to the API: a path is one of the API's, the
next page is where the API is, and a redirect to anywhere else is followed without the token.
"""

import argparse
import concurrent.futures
import http.client
import json
import os
import re
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

GITHUB_API = (os.environ.get("GITHUB_API_URL") or "https://api.github.com").rstrip("/")
# Not under the REST API on a GitHub Enterprise Server: `/api/graphql`, beside `/api/v3`
GITHUB_GRAPHQL = os.environ.get("GITHUB_GRAPHQL_URL") or "https://api.github.com/graphql"
PER_PAGE = 100
# How long to wait when GitHub says to slow down but not for how long, which it then asks to be
# longer each time.
SLOW_DOWN = 60
# How many times a request is made before giving up on it, whatever it is that keeps going wrong,
# rate limits included. A GraphQL request is made that many times for each of its own.
ATTEMPTS = 6
GRAPHQL_ATTEMPTS = 4
# REST requests are made together, GraphQL ones in turn as they are the heavier.
WORKERS = 4


class _Redirects(urllib.request.HTTPRedirectHandler):
    """Follow a redirect, but without the token if it is to somewhere else."""

    def redirect_request(self, req, fp, code, msg, headers, newurl):
        new = super().redirect_request(req, fp, code, msg, headers, newurl)
        if new is not None and _origin(newurl) != _origin(req.full_url):
            for sent in (new.headers, new.unredirected_hdrs):
                for header in [name for name in sent if name.lower() == "authorization"]:
                    del sent[header]
        return new


def _origin(url):
    parts = urllib.parse.urlsplit(url)
    return parts.scheme.lower(), parts.netloc.lower()


_opener = urllib.request.build_opener(_Redirects)


def _response(url, token, data=None):
    """What a URL returns, and the URL of the next page if it says there is one."""
    for attempt in range(ATTEMPTS):
        req = urllib.request.Request(url, data=data)
        req.add_header("Accept", "application/vnd.github+json")
        req.add_header("X-GitHub-Api-Version", "2022-11-28")
        if data:
            req.add_header("Content-Type", "application/json")
        if token:
            req.add_header("Authorization", f"Bearer {token}")
        try:
            with _opener.open(req, timeout=120) as r:
                body = r.read()
                return (json.loads(body) if body.strip() else None), _next(r.headers.get("Link"))
        except urllib.error.HTTPError as e:
            wait = _limited(e, attempt)
            if wait is not None:
                print(f"Rate limited ({e.code}): {url}", file=sys.stderr)
            elif e.code >= 500:
                print(f"Failed ({e.code}): {url}", file=sys.stderr)
                wait = 5 * (attempt + 1)
            else:
                raise
        except (OSError, http.client.HTTPException) as e:
            # Timeouts and dropped connections
            print(f"Failed ({type(e).__name__}: {e}): {url}", file=sys.stderr)
            wait = 5 * (attempt + 1)
        if attempt + 1 < ATTEMPTS:
            # There is nothing to wait for after the last one.
            print(f"Waiting {wait:.0f}s", file=sys.stderr)
            time.sleep(wait)
    raise RuntimeError(f"Giving up on {url}")


def _limited(error, attempt):
    """How long to wait if this is GitHub limiting requests, the primary limit or a secondary."""
    if error.code not in (403, 429):
        return None
    after = error.headers.get("retry-after")
    if after and after.isdigit():
        # A secondary limit, which can come with quota remaining
        return int(after) + 1
    if error.headers.get("x-ratelimit-remaining") == "0":
        reset = int(error.headers.get("x-ratelimit-reset") or 0)
        return max(reset - time.time(), 0) + 5
    if error.code == 429:
        return SLOW_DOWN * (attempt + 1)
    # Not allowed, which waiting will not change
    return None


def _next(link):
    """The URL of the next page, from a `Link` header."""
    for part in (link or "").split(","):
        found = re.match(r'\s*<([^>]*)>(.*)', part)
        if found and re.search(r';\s*rel="?next"?\s*(;|$)', found.group(2)):
            return found.group(1)
    return None


def _request(url, token, data=None):
    return _response(url, token, data)[0]


def _rooted(path):
    """Whether this is a path of the API, and so cannot be somewhere else once it is a URL."""
    return isinstance(path, str) and path.startswith("/") and not re.search(r"[\s\\]", path)


def _url(path, params=None):
    if not _rooted(path):
        # The token goes with every request.
        raise ValueError(f"Not a path of the API: {path!r}")
    url = f"{GITHUB_API}{path}"
    if params:
        url = f"{url}?{urllib.parse.urlencode(params)}"
    return url


def _get(path, token, params=None):
    return _request(_url(path, params), token)


def _paged(path, token, key, params=None):
    """The items of every page: GitHub says whether there is another, and where it is."""
    # As many to a page as there can be, unless the request has its own idea.
    items, url = [], _url(path, {"per_page": PER_PAGE, **(params or {})})
    while url:
        if not url.startswith(f"{GITHUB_API}/"):
            # The token goes with every request.
            raise RuntimeError(f"Next page of {path} is not on {GITHUB_API}: {url}")
        data, url = _response(url, token)
        chunk = data if key is True else (data or {}).get(key)
        if not isinstance(chunk, list):
            raise RuntimeError(f"No list of items in a page of {path}")
        items += chunk
    return items


def _graphql(query, token, variables=None):
    body = json.dumps(dict(query=query, variables=variables or {})).encode()
    for attempt in range(GRAPHQL_ATTEMPTS):
        data = _request(GITHUB_GRAPHQL, token, body) or dict(errors=[dict(message="No response")])
        if not data.get("errors"):
            return data["data"]
        print(f"GraphQL: {data['errors'][0].get('message')}", file=sys.stderr)
        if attempt + 1 == GRAPHQL_ATTEMPTS:
            break
        if any(error.get("type") == "RATE_LIMITED" for error in data["errors"]):
            # Unlike the REST API this is not an HTTP error, and does not say when it ends.
            reset = _get("/rate_limit", token)["resources"]["graphql"]["reset"]
            wait = max(reset - time.time(), 0) + 5
        else:
            # Mostly timeouts, which pass.
            wait = 10 * (attempt + 1)
        print(f"Waiting {wait:.0f}s", file=sys.stderr)
        time.sleep(wait)
    raise RuntimeError(f"GraphQL query failed: {data['errors']}")


def _connection(query, token, path, variables):
    nodes, cursor = [], None
    while True:
        found = _graphql(query, token, {**variables, "cursor": cursor})
        for key in path:
            found = found.get(key)
            if found is None:
                return nodes
        if "nodes" not in found or "endCursor" not in found.get("pageInfo", {}):
            raise RuntimeError(
                "Query needs the nodes and pageInfo { hasNextPage endCursor } of "
                + ".".join(path))
        nodes += found["nodes"]
        if not found["pageInfo"]["hasNextPage"]:
            return nodes
        cursor = found["pageInfo"]["endCursor"]


def fetch(request, token):
    """What GitHub returns for a request."""
    if "query" in request:
        variables = request.get("variables") or {}
        if request.get("connection"):
            return _connection(request["query"], token, request["connection"], variables)
        return _graphql(request["query"], token, variables)
    params = request.get("params") or {}
    if request.get("paged"):
        return _paged(request["path"], token, request["paged"], params)
    return _get(request["path"], token, params)


def fetch_all(requests, token):
    """What GitHub returns for each request, by its id and in the order asked for."""
    for request in requests:
        if request.get("id") in (None, ""):
            raise SystemExit(f"Request needs an id: {json.dumps(request)[:200]}")
        if ("query" in request) == ("path" in request):
            raise SystemExit(f"Request {request['id']} needs a path or a query")
        if "path" in request and not _rooted(request["path"]):
            raise SystemExit(f"Request {request['id']} needs a path which starts with a /")
    ids = [str(request["id"]) for request in requests]
    if len(set(ids)) != len(ids):
        raise SystemExit("Requests need ids which differ")
    fetched = {}
    with concurrent.futures.ThreadPoolExecutor(WORKERS) as executor:
        rest = {
            str(request["id"]): executor.submit(fetch, request, token)
            for request in requests if "path" in request
        }
        for request in requests:
            if "query" in request:
                fetched[str(request["id"])] = fetch(request, token)
        for request_id, future in rest.items():
            fetched[request_id] = future.result()
    return {request_id: fetched[request_id] for request_id in ids}


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--requests", required=True, help="File with a JSON list of requests.")
    parser.add_argument("--out", required=True, help="Where to write what is fetched (JSON).")
    args = parser.parse_args()
    token = os.environ.get("GITHUB_TOKEN") or os.environ.get("GH_TOKEN")

    with open(args.requests) as f:
        requests = json.load(f)
    fetched = fetch_all(requests, token)
    for request_id, found in fetched.items():
        size = f"{len(found)} items" if isinstance(found, list) else "fetched"
        print(f"{request_id}: {size}", file=sys.stderr)
    with open(args.out, "w") as f:
        json.dump(fetched, f)
        f.write("\n")


if __name__ == "__main__":
    main()
