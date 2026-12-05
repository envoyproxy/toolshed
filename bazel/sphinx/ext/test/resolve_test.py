import os
import unittest

from yaml_include.resolve import Lines, YAMLPathError, parse, resolve

CONFIG = os.path.join(os.path.dirname(__file__), "root", "config.yaml")


class ParseTest(unittest.TestCase):

    def test_steps(self):
        self.assertEqual(
            parse("a.b-c[0][-1].d[name=x.y].\"e.f\"['g h'=\"i]\"]"),
            [("key", "a"),
             ("key", "b-c"),
             ("index", 0),
             ("index", -1),
             ("key", "d"),
             ("match", "name", "x.y"),
             ("key", "e.f"),
             ("match", "g h", "i]")])

    def test_escapes(self):
        self.assertEqual(
            parse("\"a\\\"b'c\".'d\\'e\"f'[\"g\\\\h\"=\"i\\\"j'k\"]"),
            [("key", "a\"b'c"), ("key", "d'e\"f"), ("match", "g\\h", "i\"j'k")])
        text = "\"a\\\"b'c\":\n- name: \"i\\\"j'k\"\n  d: 1\n- name: other\n"
        self.assertEqual(resolve(text, "\"a\\\"b'c\"[name=\"i\\\"j'k\"].d"), Lines(3, 3))

    def test_starts_with_item(self):
        self.assertEqual(parse("[1].a"), [("index", 1), ("key", "a")])

    def test_invalid(self):
        for path in ("", " ", ".a", "a..b", "a[", "a[b]", "a[1]b", "a.", "a]", "a[x=]"):
            with self.subTest(path=path):
                with self.assertRaises(YAMLPathError):
                    parse(path)


class ResolveTest(unittest.TestCase):

    def setUp(self):
        with open(CONFIG) as f:
            self.text = f.read()
        self.lines = self.text.split("\n")

    def _resolve(self, path):
        return resolve(self.text, path)

    def _text(self, path):
        lines = self._resolve(path)
        return self.lines[lines.start - 1:lines.end]

    def test_key(self):
        # The line of the key, to the last line of its value.
        self.assertEqual(self._resolve("admin"), Lines(37, 41))
        self.assertEqual(self._resolve("admin.address.socket_address.port_value"), Lines(41, 41))

    def test_key_before_less_indented(self):
        # The node ends where its content does, not where the next token is.
        filters = "static_resources.listeners[0].filter_chains[0].filters[0]"
        text = self._text(filters + ".typed_config.route_config")
        self.assertEqual(text[0].strip(), "route_config:")
        self.assertEqual(text[-1].strip(), 'domains: ["*"]')
        self.assertEqual(len(text), 5)

    def test_item_by_index(self):
        self.assertEqual(self._resolve("static_resources.listeners[1]"), Lines(26, 28))
        self.assertEqual(self._resolve("static_resources.listeners[-1]"), Lines(26, 28))

    def test_item_by_match(self):
        self.assertEqual(
            self._resolve("static_resources.listeners[name=listener_1]"),
            Lines(26, 28))
        http_filters = (
            "static_resources.listeners[name=listener_0].filter_chains[0].filters"
            "[name=envoy.filters.network.http_connection_manager].typed_config.http_filters")
        self.assertEqual(
            self._text(http_filters + "[name=envoy.filters.http.router]"),
            ["          - name: envoy.filters.http.router"])

    def test_block_scalar(self):
        # The blank line after the block is not part of it.
        lua = (
            "static_resources.listeners[0].filter_chains[0].filters[0].typed_config"
            ".http_filters[0]")
        text = self._text(lua)
        self.assertEqual(text[0].strip(), "- name: envoy.filters.http.lua")
        self.assertEqual(text[-1].strip(), "end")
        self.assertEqual(self._text(lua + ".typed_config.inline_code")[-1].strip(), "end")

    def test_block_scalar_at_end(self):
        self.assertEqual(resolve("a: |\n  b\n  c", "a"), Lines(1, 3))
        self.assertEqual(resolve("a: |\n  b\n  c\n", "a"), Lines(1, 3))
        self.assertEqual(resolve("a: |\n  b\n  c\n\n\n", "a"), Lines(1, 3))
        self.assertEqual(resolve("a:\n  b: |\n    c\nd: 1\n", "a"), Lines(1, 3))

    def test_block_scalar_keep(self):
        # The blank lines after a block that keeps them are part of it.
        text = "a: |+\n  text\n\n\nb: 1\n"
        self.assertEqual(resolve(text, "a"), Lines(1, 4))
        self.assertEqual(resolve("c:\n  a: >+  # kept\n    text\n\nb: 1\n", "c"), Lines(1, 4))
        self.assertEqual(resolve("a: |+\n  text\n\n\n", "a"), Lines(1, 4))
        self.assertEqual(resolve("a: |+\n  text", "a"), Lines(1, 2))
        self.assertEqual(resolve("a: |-\n  text\n\n\nb: 1\n", "a"), Lines(1, 2))
        self.assertEqual(resolve("a: |  # not kept +\n  text\n\nb: 1\n", "a"), Lines(1, 2))
        # The header can be after an anchor or a tag, and on another line.
        self.assertEqual(resolve("a: &anchor\n  |+\n  text\n\nb: 1\n", "a"), Lines(1, 4))
        self.assertEqual(resolve("a: !!str &x |+\n  text\n\nb: 1\n", "a"), Lines(1, 3))
        self.assertEqual(resolve("a: &anchor\n  |\n  text\n\nb: 1\n", "a"), Lines(1, 3))
        self.assertEqual(
            resolve("a: &anchor # note\n  |+\n  text\n\nb: 1\n", "a"), Lines(1, 4))
        self.assertEqual(
            resolve("a: &anchor # note +\n  # more |+\n  |\n  text\n\nb: 1\n", "a"),
            Lines(1, 4))

    def test_block_scalar_spaces(self):
        # Lines of only spaces, more than the block is indented by, are content of it.
        self.assertEqual(resolve("a: |\n  x\n   \nb: 1\n", "a"), Lines(1, 3))
        self.assertEqual(resolve("c:\n  a: |-\n    x\n     \nb: 1\n", "c"), Lines(1, 4))
        self.assertEqual(resolve("c:\n- |\n  x\n   \n  \n\nb: 1\n", "c"), Lines(1, 4))
        # Not where they are as many as the block is indented by.
        self.assertEqual(resolve("a: |\n  x\n  \nb: 1\n", "a"), Lines(1, 2))
        # Lines with a tab (or another character but a space) are content too.
        self.assertEqual(resolve("a: |\n  \t\nb: 1\n", "a"), Lines(1, 2))
        self.assertEqual(resolve("a: |\n  x\n  \xa0\nb: 1\n", "a"), Lines(1, 3))
        # Where the header sets the indentation, all the lines are kept.
        self.assertEqual(resolve("a: |2\n   x\n  \nb: 1\n", "a"), Lines(1, 3))

    def test_block_header_scan(self):
        # Scanning for the header takes as long as the text (and not exponentially longer).
        import time
        text = "a: #" + "\t#" * 100000 + "\n  |+\n  text\n\nb: 1\n"
        started = time.monotonic()
        self.assertEqual(resolve(text, "a"), Lines(1, 4))
        self.assertLess(time.monotonic() - started, 5)

    def test_flow(self):
        address = "static_resources.listeners[0].address"
        self.assertEqual(self._resolve(address), Lines(4, 5))
        self.assertEqual(self._resolve(address + ".socket_address.port_value"), Lines(5, 5))
        self.assertEqual(resolve("a: {b: 1,\n  c: 2}\nd: 3\n", "a"), Lines(1, 2))
        self.assertEqual(resolve("a: []\nb: {}\n", "b"), Lines(2, 2))

    def test_quoted_key(self):
        self.assertEqual(
            self._text(
                "static_resources.clusters[0].typed_per_filter_config"
                '."envoy.filters.http.lua"'),
            ["      envoy.filters.http.lua:", "        disabled: true"])

    def test_last_of_document(self):
        self.assertEqual(self._resolve("admin.address"), Lines(38, 41))
        self.assertEqual(resolve("a:\n  b: 1", "a"), Lines(1, 2))

    def test_empty_value(self):
        self.assertEqual(resolve("a:\n  b:\n  c: 1\nd: 2\n", "a.b"), Lines(2, 2))
        self.assertEqual(resolve("a:\n  b:\n", "a"), Lines(1, 2))

    def test_item_marker(self):
        # An item starts at its `-`, which can be on a line of its own.
        text = "a:\n- # item\n  name: x\n  b: 1\n- name: y\n-\n  - c\n"
        self.assertEqual(resolve(text, "a[0]"), Lines(2, 4))
        self.assertEqual(resolve(text, "a[name=x]"), Lines(2, 4))
        self.assertEqual(resolve(text, "a[name=y]"), Lines(5, 5))
        self.assertEqual(resolve(text, "a[2]"), Lines(6, 7))
        self.assertEqual(resolve(text, "a[-1]"), Lines(6, 7))
        self.assertEqual(resolve(text, "a[2][0]"), Lines(7, 7))
        self.assertEqual(resolve("a:\n- - b\n  - c\n", "a[0][1]"), Lines(3, 3))
        self.assertEqual(resolve("a: [b, c]\n", "a[1]"), Lines(1, 1))

    def test_explicit_key(self):
        # A key with no `:` has a value that is marked as where the next token is.
        text = "a:\n  ? b\nc: 1\n"
        self.assertEqual(resolve(text, "a"), Lines(1, 2))
        self.assertEqual(resolve(text, "a.b"), Lines(2, 2))
        self.assertEqual(resolve("a:\n  ? b\n\n# end\n", "a"), Lines(1, 2))
        self.assertEqual(resolve("a:\n- ? b\n- c\nd: 1\n", "a[0]"), Lines(2, 2))
        # A key after a `?` on a line of its own starts at the `?`.
        self.assertEqual(resolve("?\n  a\n: 1\nb: 2\n", "a"), Lines(1, 3))
        self.assertEqual(resolve("b: 2\n? # note\n  a\n: 1\n", "a"), Lines(2, 4))
        self.assertEqual(resolve("c:\n  ?\n    a\n  : 1\n", "c.a"), Lines(2, 4))
        self.assertEqual(resolve("{?\n  a\n: 1}\n", "a"), Lines(2, 3))
        # Also after the indicator of a compact collection.
        self.assertEqual(resolve("a:\n- ?\n    b\n  : 1\n", "a[0].b"), Lines(2, 4))
        self.assertEqual(resolve("a:\n- - ?\n      b\n    : 1\n", "a[0][0].b"), Lines(2, 4))
        self.assertEqual(resolve("a:\n- ? b\n  : 1\n", "a[0].b"), Lines(2, 3))
        # A key over more than one line, with no value.
        self.assertEqual(resolve('? "a\n  b"\n:\nc: 1\n', "a b"), Lines(1, 2))

    def test_alias(self):
        text = "a: &anchor\n  b: 1\n  c: 2\nd:\n  e: *anchor\n  f: 3\n"
        self.assertEqual(resolve(text, "d.e"), Lines(5, 5))
        self.assertEqual(resolve(text, "d"), Lines(4, 6))
        self.assertEqual(resolve(text, "a"), Lines(1, 3))
        # A node that ends with an alias ends where the alias is.
        self.assertEqual(
            resolve("a: &anchor\n  b: 1\n  c: 2\nd:\n  e: *anchor\n", "d"),
            Lines(4, 5))
        with self.assertRaisesRegex(YAMLPathError, "`d.e` is an alias"):
            resolve(text, "d.e.b")

    def test_alias_in_sequence(self):
        text = "a: &anchor\n  name: x\n  b: 1\nc:\n- name: y\n- *anchor\n- name: z\n"
        self.assertEqual(resolve(text, "c[1]"), Lines(6, 6))
        self.assertEqual(resolve(text, "c[name=x]"), Lines(6, 6))
        self.assertEqual(resolve(text, "c[name=z]"), Lines(7, 7))
        self.assertEqual(resolve(text, "c"), Lines(4, 7))
        self.assertEqual(
            resolve("a: &anchor\n  b: 1\nc:\n- d: 2\n- *anchor\n", "c"),
            Lines(3, 5))
        self.assertEqual(resolve("a: &anchor 1\nb: *anchor\nc: 2\n", "b"), Lines(2, 2))

    def test_comments(self):
        # A comment in a node is included with it, and one after it is not.
        text = "a:\n  # one\n  b: 1\n  # two\nc: 2\n"
        self.assertEqual(resolve(text, "a"), Lines(1, 3))

    def test_documents(self):
        text = "a: 1\n---\na: 2\nb:\n  c: 3\n"
        self.assertEqual(resolve(text, "a"), Lines(1, 1))
        self.assertEqual(resolve(text, "b", document=1), Lines(4, 5))
        with self.assertRaisesRegex(YAMLPathError, "no document 2"):
            resolve(text, "a", document=2)

    def test_errors(self):
        errors = {
            "nope": "the document` has no key `nope` \\(it has: static_resources, admin\\)",
            "admin.nope": "`admin` has no key `nope`",
            "admin[0]": "`admin` is not a sequence",
            "static_resources.listeners.name": "`static_resources.listeners` is not a mapping",
            "static_resources.listeners[2]": "has no item 2 \\(it has 2\\)",
            "static_resources.listeners[name=nope]": "has no item with `name: nope`",
            "admin.address.socket_address.address.x": "is not a mapping"}
        for path, message in errors.items():
            with self.subTest(path=path):
                with self.assertRaisesRegex(YAMLPathError, message):
                    self._resolve(path)

    def test_ambiguous_match(self):
        text = "a:\n- name: x\n- name: x\n"
        with self.assertRaisesRegex(YAMLPathError, "has 2 items with `name: x`"):
            resolve(text, "a[name=x]")

    def test_duplicate_key(self):
        with self.assertRaisesRegex(YAMLPathError, "the document` has 2 keys `a`"):
            resolve("a: 1\nb: 2\na: 3\n", "a")

    def test_merge(self):
        text = "a: &anchor\n  b: 1\nc:\n  <<: *anchor\n  d: 2\n"
        self.assertEqual(resolve(text, "c"), Lines(3, 5))
        with self.assertRaisesRegex(YAMLPathError, "`c` has no key `b`"):
            resolve(text, "c.b")

    def test_line_breaks(self):
        self.assertEqual(resolve("a: 1\r\nb:\r\n  c: 2\r\n", "b"), Lines(2, 3))
        for text in ("a: 1\rb: 2\r", "a: 1\x0cb\nc: 2\n", "a: 1\u2028b: 2\n"):
            with self.subTest(text=text):
                with self.assertRaisesRegex(YAMLPathError, "line breaks that are not newlines"):
                    resolve(text, "a")

    def test_invalid_yaml(self):
        with self.assertRaisesRegex(YAMLPathError, "cannot be parsed"):
            resolve("a: [", "a")


if __name__ == "__main__":
    unittest.main()
