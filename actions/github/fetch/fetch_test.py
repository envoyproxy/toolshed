#!/usr/bin/env python3
"""Tests for `fetch.py`, with GitHub stubbed out: `python3 -m unittest fetch_test.py`"""

import io
import json
import os
import sys
import unittest
import urllib.error
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import fetch  # noqa: E402

QUERY = "query($cursor: String) { repository { things(after: $cursor) { nodes { n } } } }"


def _page(nodes, cursor=None):
    things = dict(nodes=nodes, pageInfo=dict(hasNextPage=bool(cursor), endCursor=cursor))
    return dict(data=dict(repository=dict(things=things)))


class Response:

    def __init__(self, data, link=None, body=None):
        self.data = data
        self.body = body
        self.headers = dict(Link=link) if link else {}

    def __enter__(self):
        return self

    def __exit__(self, *args):
        return False

    def read(self):
        return json.dumps(self.data).encode() if self.body is None else self.body


def _link(page, *others):
    return ", ".join((f'<https://api.github.com{page}>; rel="next"',) + others)


def _error(code, **headers):
    return urllib.error.HTTPError("https://api", code, "error", headers, io.BytesIO(b""))


class FetchTest(unittest.TestCase):

    def setUp(self):
        self.sleep = mock.patch.object(fetch.time, "sleep").start()
        self.urlopen = mock.patch.object(fetch._opener, "open").start()
        self.stderr = mock.patch.object(fetch.sys, "stderr", io.StringIO()).start()
        self.addCleanup(mock.patch.stopall)

    def _responses(self, *responses):
        self.urlopen.side_effect = [
            response if isinstance(response, (Exception, Response)) else Response(response)
            for response in responses
        ]

    def _urls(self):
        return [call.args[0].full_url for call in self.urlopen.call_args_list]

    def _logged(self):
        return self.stderr.getvalue().splitlines()

    def _bodies(self):
        return [json.loads(call.args[0].data) for call in self.urlopen.call_args_list]

    def test_rest(self):
        self._responses(dict(name="toolshed"))
        request = dict(id="repo", path="/repos/o/r", params=dict(a="b c"))
        self.assertEqual(fetch.fetch(request, "TOKEN"), dict(name="toolshed"))
        self.assertEqual(self._urls(), ["https://api.github.com/repos/o/r?a=b+c"])
        sent = self.urlopen.call_args.args[0]
        self.assertEqual(sent.get_header("Authorization"), "Bearer TOKEN")

    def test_rest_without_a_token(self):
        self._responses([])
        fetch.fetch(dict(id="refs", path="/repos/o/r/git/matching-refs/heads/v"), None)
        self.assertIsNone(self.urlopen.call_args.args[0].get_header("Authorization"))

    def test_rest_paged_by_key(self):
        self._responses(
            Response(dict(jobs=[1, 2]), _link("/runs/1/jobs?filter=latest&per_page=100&page=2")),
            dict(jobs=[3]))
        request = dict(id=1, path="/runs/1/jobs", params=dict(filter="latest"), paged="jobs")
        self.assertEqual(fetch.fetch(request, None), [1, 2, 3])
        self.assertEqual(
            self._urls(), [
                "https://api.github.com/runs/1/jobs?per_page=100&filter=latest",
                "https://api.github.com/runs/1/jobs?filter=latest&per_page=100&page=2",
            ])

    def test_rest_paged_lists(self):
        self._responses(Response([1], _link("/things?page=2")), [2])
        self.assertEqual(fetch.fetch(dict(id=1, path="/things", paged=True), None), [1, 2])

    def test_rest_paged_is_as_far_as_github_says(self):
        # A short page can have another after it, and a full one need not.
        full = list(range(fetch.PER_PAGE))
        prev = '<https://api.github.com/things?page=1>; rel="prev"'
        last = '<https://api.github.com/things?page=3>; rel="last"'
        self._responses(
            Response(
                [1], f'{prev}, <https://api.github.com/things?page=2>; rel=next ; x="y", {last}'),
            Response([], _link("/things?page=3", last)),
            Response(full, f"{prev}, {last}"))
        self.assertEqual(fetch.fetch(dict(id=1, path="/things", paged=True), None), [1] + full)
        self.assertEqual(self.urlopen.call_count, 3)

    def test_rest_paged_stays_with_github(self):
        elsewhere = '<https://api.github.com.example.com/things?page=2>; rel="next"'
        self._responses(Response([1], elsewhere))
        with self.assertRaises(RuntimeError):
            fetch.fetch(dict(id=1, path="/things", paged=True), "TOKEN")
        self.assertEqual(self.urlopen.call_count, 1)

    def test_rest_paged_needs_a_list(self):
        for paged, page in (("jobs", dict(message="Nope")), ("jobs", None), (True, dict(jobs=[]))):
            self._responses(Response(page, body=b"" if page is None else None))
            with self.assertRaises(RuntimeError):
                fetch.fetch(dict(id=1, path="/runs/1/jobs", paged=paged), None)

    def test_rest_nothing_returned(self):
        self._responses(Response(None, body=b""))
        self.assertIsNone(fetch.fetch(dict(id=1, path="/empty"), None))

    def test_rest_path_is_one_of_the_api(self):
        # Or it could be a URL of somewhere else, which would be sent the token
        for path in (".attacker.invalid/probe", "@attacker.invalid/", "repos/o/r", "", None,
                     ":80@attacker.invalid/", "/repos/o/r\n", "/repos o", "/\\attacker.invalid"):
            for paged in (None, True):
                with self.assertRaises(ValueError):
                    fetch.fetch(dict(id=1, path=path, paged=paged), "TOKEN")
            with self.assertRaises(SystemExit):
                fetch.fetch_all([dict(id=1, path=path)], "TOKEN")
        self.urlopen.assert_not_called()

    def test_redirect_elsewhere_is_without_the_token(self):
        redirects = fetch._Redirects()

        def follow(url, to):
            sent = fetch.urllib.request.Request(url)
            sent.add_header("Authorization", "Bearer TOKEN")
            sent.add_header("Accept", "application/vnd.github+json")
            return redirects.redirect_request(sent, None, 302, "Found", {}, to)

        same = follow("https://api.github.com/repos/o/old", "https://api.github.com/repos/o/new")
        self.assertEqual(same.get_header("Authorization"), "Bearer TOKEN")
        for elsewhere in ("https://blobs.example.com/logs?sig=1",
                          "http://api.github.com/repos/o/new",
                          "https://api.github.com.example.com/repos/o/new"):
            moved = follow("https://api.github.com/repos/o/old", elsewhere)
            self.assertIsNone(moved.get_header("Authorization"))
            self.assertEqual(moved.get_header("Accept"), "application/vnd.github+json")

    def test_rest_error_is_raised(self):
        self._responses(_error(404))
        with self.assertRaises(urllib.error.HTTPError):
            fetch.fetch(dict(id=1, path="/nothing"), None)
        self.sleep.assert_not_called()

    def test_rest_server_error_is_retried(self):
        self._responses(_error(502), TimeoutError("timed out"), dict(ok=True))
        self.assertEqual(fetch.fetch(dict(id=1, path="/flaky"), None), dict(ok=True))
        self.assertEqual([call.args[0] for call in self.sleep.call_args_list], [5, 10])
        # What it was retried for is logged, with how long was waited
        self.assertEqual(
            self._logged(), [
                "Failed (502): https://api.github.com/flaky",
                "Waiting 5s",
                "Failed (TimeoutError: timed out): https://api.github.com/flaky",
                "Waiting 10s",
            ])

    def test_rest_params_are_the_requests_own(self):
        self._responses(dict(ok=True), dict(items=[]))
        params = dict(path="README.md", token="t", key="k", per_page=5, page=9)
        fetch.fetch(dict(id=1, path="/commits", params=params), None)
        fetch.fetch(dict(id=2, path="/commits", params=params, paged="items"), None)
        self.assertEqual(
            self._urls(), [
                "https://api.github.com/commits?path=README.md&token=t&key=k&per_page=5&page=9",
                "https://api.github.com/commits?per_page=5&path=README.md&token=t&key=k&page=9",
            ])

    def test_rest_secondary_limit_is_waited_for(self):
        # With quota remaining, and as either status
        self._responses(
            _error(403, **{"retry-after": "60", "x-ratelimit-remaining": "4000"}),
            _error(429, **{"retry-after": "30"}), dict(ok=True))
        self.assertEqual(fetch.fetch(dict(id=1, path="/limited"), None), dict(ok=True))
        self.assertEqual([call.args[0] for call in self.sleep.call_args_list], [61, 31])
        self.assertEqual(
            self._logged(), [
                "Rate limited (403): https://api.github.com/limited",
                "Waiting 61s",
                "Rate limited (429): https://api.github.com/limited",
                "Waiting 31s",
            ])

    def test_rest_slow_down_without_saying_how_long(self):
        self._responses(_error(429), _error(429), dict(ok=True))
        self.assertEqual(fetch.fetch(dict(id=1, path="/limited"), None), dict(ok=True))
        self.assertEqual([call.args[0] for call in self.sleep.call_args_list], [60, 120])

    def test_rest_forbidden_is_raised(self):
        self._responses(_error(403, **{"x-ratelimit-remaining": "4000"}))
        with self.assertRaises(urllib.error.HTTPError):
            fetch.fetch(dict(id=1, path="/private"), None)
        self.sleep.assert_not_called()

    def test_rest_rate_limit_is_waited_for(self):
        limited = _error(403, **{"x-ratelimit-remaining": "0", "x-ratelimit-reset": "1060"})
        self._responses(limited, dict(ok=True))
        with mock.patch.object(fetch.time, "time", return_value=1000):
            self.assertEqual(fetch.fetch(dict(id=1, path="/limited"), None), dict(ok=True))
        self.sleep.assert_called_once_with(65)

    def test_rest_gives_up(self):
        self._responses(*[_error(500)] * fetch.ATTEMPTS)
        with self.assertRaises(RuntimeError):
            fetch.fetch(dict(id=1, path="/broken"), None)
        # And does not wait once it has
        self.assertEqual([call.args[0] for call in self.sleep.call_args_list], [5, 10, 15, 20, 25])
        # The last attempt is logged too, with nothing to wait for after it
        failed = "Failed (500): https://api.github.com/broken"
        self.assertEqual(self._logged().count(failed), fetch.ATTEMPTS)
        self.assertEqual(self._logged()[-1], failed)

    def test_rest_gives_up_on_a_limit_which_does_not_lift(self):
        self._responses(*[_error(429, **{"retry-after": "60"})] * fetch.ATTEMPTS)
        with self.assertRaises(RuntimeError):
            fetch.fetch(dict(id=1, path="/limited"), None)
        self.assertEqual(self.urlopen.call_count, fetch.ATTEMPTS)
        self.assertEqual(self.sleep.call_count, fetch.ATTEMPTS - 1)
        self.assertEqual(
            self._logged().count("Rate limited (429): https://api.github.com/limited"),
            fetch.ATTEMPTS)

    def test_graphql(self):
        self._responses(dict(data=dict(viewer=dict(login="me"))))
        request = dict(id="me", query="{ viewer { login } }", variables=dict(a=1))
        self.assertEqual(fetch.fetch(request, None), dict(viewer=dict(login="me")))
        self.assertEqual(self._urls(), ["https://api.github.com/graphql"])
        self.assertEqual(self._bodies(), [dict(query="{ viewer { login } }", variables=dict(a=1))])

    def test_graphql_variables_are_the_requests_own(self):
        self._responses(dict(data=dict(ok=True)), _page([1]))
        variables = dict(query="q", token="t", path="p")
        fetch.fetch(dict(id=1, query="{ ok }", variables=variables), None)
        fetch.fetch(
            dict(id=2, query=QUERY, variables=variables, connection=["repository", "things"]),
            None)
        self.assertEqual(
            [body["variables"] for body in self._bodies()],
            [variables, dict(variables, cursor=None)])

    def test_graphql_has_its_own_endpoint(self):
        self._responses(dict(data=dict(ok=True)))
        enterprise = "https://github.example.com/api/graphql"
        with mock.patch.object(fetch, "GITHUB_GRAPHQL", enterprise):
            fetch.fetch(dict(id=1, query="{ ok }"), None)
        self.assertEqual(self._urls(), [enterprise])
        sent = self.urlopen.call_args.args[0]
        self.assertEqual(sent.get_header("Content-type"), "application/json")

    def test_graphql_connection_needs_its_page_info(self):
        self._responses(dict(data=dict(repository=dict(things=dict(nodes=[1])))))
        request = dict(id="things", query=QUERY, connection=["repository", "things"])
        with self.assertRaises(RuntimeError):
            fetch.fetch(request, None)

    def test_graphql_connection_is_paged(self):
        self._responses(_page([1, 2], "CURSOR"), _page([3]))
        request = dict(
            id="things",
            query=QUERY,
            variables=dict(owner="o"),
            connection=["repository", "things"])
        self.assertEqual(fetch.fetch(request, None), [1, 2, 3])
        self.assertEqual(
            [body["variables"] for body in self._bodies()],
            [dict(owner="o", cursor=None), dict(owner="o", cursor="CURSOR")])

    def test_graphql_connection_which_is_not_there(self):
        self._responses(dict(data=dict(repository=None)))
        request = dict(id="things", query=QUERY, connection=["repository", "things"])
        self.assertEqual(fetch.fetch(request, None), [])

    def test_graphql_error_is_retried(self):
        self._responses(dict(errors=[dict(message="timeout")]), dict(data=dict(ok=True)))
        self.assertEqual(fetch.fetch(dict(id=1, query="{ ok }"), None), dict(ok=True))
        self.sleep.assert_called_once_with(10)

    def test_graphql_rate_limit_is_waited_for(self):
        self._responses(
            dict(errors=[dict(type="RATE_LIMITED", message="limited")]),
            dict(resources=dict(graphql=dict(reset=1030))), dict(data=dict(ok=True)))
        with mock.patch.object(fetch.time, "time", return_value=1000):
            self.assertEqual(fetch.fetch(dict(id=1, query="{ ok }"), None), dict(ok=True))
        self.assertEqual(self._urls()[1], "https://api.github.com/rate_limit")
        self.sleep.assert_called_once_with(35)

    def test_graphql_gives_up(self):
        self._responses(*[dict(errors=[dict(message="broken")])] * fetch.GRAPHQL_ATTEMPTS)
        with self.assertRaises(RuntimeError):
            fetch.fetch(dict(id=1, query="{ ok }"), None)
        self.assertEqual([call.args[0] for call in self.sleep.call_args_list], [10, 20, 30])

    def test_graphql_gives_up_on_a_limit_which_does_not_lift(self):
        limited = dict(errors=[dict(type="RATE_LIMITED", message="limited")])
        reset = dict(resources=dict(graphql=dict(reset=1030)))
        # Asked when it lifts each time but the last, when there is nothing to wait for
        self._responses(*[limited, reset] * (fetch.GRAPHQL_ATTEMPTS - 1), limited)
        with mock.patch.object(fetch.time, "time", return_value=1000):
            with self.assertRaises(RuntimeError):
                fetch.fetch(dict(id=1, query="{ ok }"), None)
        asked = self._urls().count("https://api.github.com/graphql")
        self.assertEqual(asked, fetch.GRAPHQL_ATTEMPTS)
        self.assertEqual([call.args[0] for call in self.sleep.call_args_list], [35, 35, 35])

    def test_fetch_all_is_by_id_in_the_order_asked_for(self):
        requests = [
            dict(id="b", path="/b"),
            dict(id=7, query="{ seven }"),
            dict(id="a", path="/a"),
        ]
        with mock.patch.object(fetch, "fetch", side_effect=lambda request, token: request["id"]):
            fetched = fetch.fetch_all(requests, None)
        self.assertEqual(list(fetched.items()), [("b", "b"), ("7", 7), ("a", "a")])

    def test_fetch_all_needs_ids_which_differ(self):
        with self.assertRaises(SystemExit):
            fetch.fetch_all([dict(id=1, path="/a"), dict(id="1", path="/b")], None)

    def test_fetch_all_needs_ids(self):
        for request in (dict(path="/a"), dict(id=None, path="/a"), dict(id="", query="{ a }")):
            with self.assertRaises(SystemExit):
                fetch.fetch_all([request], None)

    def test_fetch_all_needs_a_path_or_a_query(self):
        with self.assertRaises(SystemExit):
            fetch.fetch_all([dict(id=1)], None)
        with self.assertRaises(SystemExit):
            fetch.fetch_all([dict(id=1, path="/a", query="{ a }")], None)


if __name__ == "__main__":
    unittest.main()
