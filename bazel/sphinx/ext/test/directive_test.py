import html
import os
import re
import shutil
import subprocess
import sys
import tempfile
import unittest

ROOT = os.path.join(os.path.dirname(__file__), "root")
NAMES = ("route-config", "admin-address", "http-filters", "lines", "plain")


def sphinx_build(source, *args):
    """Run Sphinx on a source directory: the completed process, and the directory of html."""
    out = os.path.join(source, "_build")
    env = dict(os.environ, PYTHONPATH=os.pathsep.join(sys.path))
    return (
        subprocess.run(
            [sys.executable, "-m", "sphinx", "-q", "-b", "html", *args, source, out],
            env=env,
            capture_output=True,
            text=True),
        out)


class DirectiveTest(unittest.TestCase):

    def setUp(self):
        self.tmp = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, self.tmp)
        # The files are copied without their permissions, as they can be read only.
        self.source = os.path.join(self.tmp, "root")
        os.mkdir(self.source)
        for name in os.listdir(ROOT):
            shutil.copyfile(os.path.join(ROOT, name), os.path.join(self.source, name))

    def _blocks(self, *args):
        """The html of each of the includes in the docs, by its name."""
        result, out = sphinx_build(self.source, *args)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stderr, "")
        with open(os.path.join(out, "index.html")) as f:
            page = f.read()
        starts = sorted((page.index('id="%s"' % name), name) for name in NAMES)
        ends = [start for start, _ in starts[1:]] + [len(page)]
        return {name: page[start:end] for (start, name), end in zip(starts, ends)}

    def _lines(self, block):
        """The lines of an include: `(number, emphasized, text)`."""
        pre = re.search(r"<pre>(.*?)</pre>", block, re.S).group(1)
        lines = []
        for line in pre.rstrip("\n").split("\n"):
            number = re.search(r'<span class="linenos">\s*(\d+)</span>', line)
            lines.append((
                int(number.group(1)) if number else None,
                '<span class="hll">' in line,
                html.unescape(
                    re.sub(r'<span class="linenos">.*?</span>|<[^>]+>', "", line)).strip()))
        return lines

    def _fails(self, rst, message):
        with open(os.path.join(self.source, "index.rst"), "w") as f:
            f.write("Fails\n=====\n\n.. yamlinclude:: config.yaml\n" + rst)
        result, _ = sphinx_build(self.source)
        self.assertNotEqual(result.returncode, 0)
        self.assertRegex(result.stderr, message)

    def test_path(self):
        block = self._blocks()["route-config"]
        lines = self._lines(block)
        # By default, a line either side of the node (12-16), which is emphasized.
        self.assertEqual([number for number, _, _ in lines], [11, 12, 13, 14, 15, 16, 17])
        self.assertEqual(lines[1][2], "route_config:")
        self.assertEqual(lines[-2][2], 'domains: ["*"]')
        self.assertEqual(
            [emphasized for _, emphasized, _ in lines],
            [False, True, True, True, True, True, False])
        self.assertRegex(
            block,
            r'<div class="code-block-caption">.*<a class="reference download internal"[^>]*'
            r'href="[^"]*config\.yaml"[^>]*>.*config\.yaml')

    def test_context(self):
        block = self._blocks()["admin-address"]
        lines = self._lines(block)
        # 2 lines either side of line 40, as far as the end of the file.
        self.assertEqual([number for number, _, _ in lines], [38, 39, 40, 41])
        self.assertEqual(
            [emphasized for _, emphasized, _ in lines],
            [False, False, True, False])
        self.assertEqual(lines[2][2], "address: 0.0.0.0")
        self.assertNotIn("code-block-caption", block)

    def test_emphasize(self):
        block = self._blocks()["http-filters"]
        lines = self._lines(block)
        self.assertEqual(lines[0][2], "http_filters:")
        self.assertEqual({number for number, _, _ in lines}, {None})
        self.assertEqual(
            [text for _, emphasized, text in lines if emphasized],
            ["typed_config:",
             "inline_code: |",
             "function envoy_on_request(handle)",
             'handle:logInfo("request")',
             "end",
             "- name: envoy.filters.http.router"])
        self.assertIn("The HTTP filters", block)
        self.assertNotIn("download", block)

    def test_file(self):
        # The defaults are the same without a path, as far as the directive does not say.
        block = self._blocks()["lines"]
        self.assertEqual(
            self._lines(block),
            [(3, False, "- name: listener_0"), (4, False, "address:")])
        self.assertIn("download", block)
        self.assertIn("highlight-yaml", block)

    def test_file_numbers(self):
        # Lines that Sphinx cannot number as they are in the file are numbered from 1.
        for options, numbers in (
                ("   :lines: 3-4\n   :lineno-start: 7\n", [7, 8]),
                ("   :lines: 3,5\n", [1, 2]),
                ("   :lines: 3,4\n", [3, 4]),
                ("   :lines: 4,3\n", [1, 2]),
                ("   :lines: 3-\n", list(range(3, 42))),
                ("   :lines: 3-4\n   :prepend: one\n", [1, 2, 3]),
                ("   :start-at: admin\n   :end-at: address\n", [37, 38]),
                ("   :lines: 3\n   :no-linenos:\n", [None])):
            with self.subTest(options=options):
                with open(os.path.join(self.source, "index.rst"), "w") as f:
                    f.write(
                        "Numbers\n=======\n\n.. yamlinclude:: config.yaml\n   :name: lines\n"
                        + options)
                result, out = sphinx_build(self.source)
                self.assertEqual(result.returncode, 0, result.stderr)
                with open(os.path.join(out, "index.html")) as f:
                    page = f.read()
                self.assertEqual(
                    [number for number, _, _ in self._lines(page[page.index('id="lines"'):])],
                    numbers)

    def test_file_insertion_disabled(self):
        # Nothing is read, and `literalinclude` warns that it cannot include.
        with open(os.path.join(self.source, "conf.py"), "a") as f:
            f.write(
                "\ndef setup(app):\n"
                "    app.connect('doctree-read', lambda *args: None)\n"
                "    from docutils.parsers.rst import Parser\n"
                "    from sphinx.parsers import RSTParser\n"
                "    class NoInsertion(RSTParser):\n"
                "        def parse(self, inputstring, document):\n"
                "            document.settings.file_insertion_enabled = False\n"
                "            super().parse(inputstring, document)\n"
                "    app.add_source_parser(NoInsertion, override=True)\n")
        with open(os.path.join(self.source, "index.rst"), "w") as f:
            f.write("Disabled\n========\n\n.. yamlinclude:: nonexistent.yaml\n   :path: nope\n")
        result, _ = sphinx_build(self.source)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertRegex(result.stderr, "File insertion disabled")
        self.assertNotIn("nonexistent", result.stderr)

    def test_plain(self):
        block = self._blocks()["plain"]
        self.assertEqual(
            self._lines(block),
            [(None, False, "static_resources:"), (None, False, "listeners:")])
        self.assertNotIn("code-block-caption", block)

    def test_config(self):
        blocks = self._blocks(
            "-D", "yaml_include_caption=0",
            "-D", "yaml_include_context=0")
        self.assertEqual(
            {number for number, _, _ in self._lines(self._blocks(
                "-D", "yaml_include_linenos=0")["route-config"])},
            {None})
        self.assertNotIn("code-block-caption", blocks["route-config"])
        lines = self._lines(blocks["route-config"])
        self.assertEqual([number for number, _, _ in lines], [12, 13, 14, 15, 16])
        self.assertFalse(any(emphasized for _, emphasized, _ in lines))
        # What the directive says is used rather than the config.
        self.assertEqual(
            [number for number, _, _ in self._lines(blocks["admin-address"])],
            [38, 39, 40, 41])
        self.assertIn("The HTTP filters", blocks["http-filters"])

    def test_missing_path(self):
        self._fails(
            "   :path: admin.nope\n",
            r"index\.rst:4: yamlinclude of config\.yaml: `admin` has no key `nope`")

    def test_missing_emphasize(self):
        self._fails(
            "   :path: admin\n   :emphasize: address.nope\n",
            "`admin.address` has no key `nope`")

    def test_conflicts(self):
        self._fails(
            "   :path: admin\n   :lines: 1-2\n   :emphasize-lines: 1\n",
            "`emphasize-lines`, `lines` cannot be used with `path`")
        self._fails(
            "   :path: admin\n   :prepend: one\n   :append: two\n",
            "`append`, `prepend` cannot be used with `path`")
        self._fails(
            "   :path: admin\n   :caption: Admin\n   :no-caption:\n",
            "`caption` cannot be used with `no-caption`")

        self._fails(
            "   :path: admin\n   :linenos:\n   :no-linenos:\n",
            "`linenos` cannot be used with `no-linenos`")

    def test_options_without_path(self):
        self._fails(
            "   :context: 2\n   :emphasize: admin\n",
            "`context` can only be used with `path`")
        self._fails("   :document: 0\n", "`document` can only be used with `path` or `emphasize`")
        self._fails(
            "   :emphasize: admin\n   :lines: 1-3\n",
            "`lines` cannot be used with `emphasize`")
        self._fails("   :emphasize: admin.nope\n", "`admin` has no key `nope`")

    def test_file_emphasize(self):
        # Without a path, the whole file, with the nodes emphasized from the root.
        with open(os.path.join(self.source, "index.rst"), "w") as f:
            f.write(
                "Emphasize\n=========\n\n.. yamlinclude:: config.yaml\n   :name: lines\n"
                "   :emphasize:\n      admin.address\n         socket_address.address\n"
                "      static_resources\n         .listeners\n         [0].name\n")
        result, out = sphinx_build(self.source)
        self.assertEqual(result.returncode, 0, result.stderr)
        with open(os.path.join(out, "index.html")) as f:
            page = f.read()
        lines = self._lines(page[page.index('id="lines"'):])
        with open(os.path.join(ROOT, "config.yaml")) as f:
            self.assertEqual(len(lines), len(f.read().rstrip("\n").split("\n")))
        self.assertEqual(lines[0][0], 1)
        self.assertEqual(
            [(number, text) for number, emphasized, text in lines if emphasized],
            [(3, "- name: listener_0"), (40, "address: 0.0.0.0")])


if __name__ == "__main__":
    unittest.main()
