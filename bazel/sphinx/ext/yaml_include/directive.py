"""`yamlinclude`: a `literalinclude` for YAML, that can include a node of a file by its path.

```rst
.. yamlinclude:: _include/envoy.yaml
   :path: static_resources.listeners[name=listener_0].filter_chains[0].filters[0]
   :emphasize: typed_config.route_config
```

It takes the options of `literalinclude`, and:

- `path`: the path to the node to include (see `resolve.py`). Without it, the file is included.
  A long path can go on over more lines, which follow on from each other as steps of the path
  do (with a `.` between them, unless a line starts with `[`):

  ```rst
  .. yamlinclude:: _include/envoy.yaml
     :path:
        static_resources.listeners[name=listener_0]
        filter_chains[0]
        filters[name=envoy.filters.network.http_connection_manager]
        typed_config.route_config
  ```
- `emphasize`: paths to emphasize, one to a line, from the node that is included. Without a
  `path`, they are from the root of the document, and the whole file is included. A long path
  can go on over lines that are indented more than its first, as for `path`:

  ```rst
     :emphasize:
        route_config.virtual_hosts[name=local_service]
           routes[0].typed_per_filter_config
        http_filters[name=envoy.filters.http.lua]
  ```
- `context`: how many lines to show either side of the node, which is then emphasized (unless
  there is an `emphasize`). The default is `yaml_include_context` in `conf.py`, which is `1`:
  `0` shows the node alone, and emphasizes nothing of it that is not in `emphasize`.
- `document`: which document of the file the paths are in, from `0` (the default).
- `no-caption`: do not caption the include, eg for the 2nd of some snippets of the same file.
- `no-linenos`: do not number the lines.

With a `path`, the lines to include, the numbers that they are given, and the lines to
emphasize are all worked out from the paths, so the options of `literalinclude` that set them
cannot be used. A path that the file does not have fails the build.

Unless the directive says otherwise:

- the language is `yaml`
- the lines are numbered, as they are in the file (`no-linenos`, or `yaml_include_linenos =
  False` in `conf.py`, which `linenos` then overrides). Without a `path`, lines that are added
  to (`prepend`, `append`), or that do not follow each other, are numbered from 1
- the include is captioned with a link to download the file (`caption`, `no-caption`, or
  `yaml_include_caption = False` in `conf.py`)
"""

import os
import re

from docutils.parsers.rst import directives

from sphinx.directives.code import LiteralInclude
from sphinx.errors import ExtensionError
from sphinx.util import parselinenos

from yaml_include.resolve import YAMLPathError, resolve

# The options of `literalinclude` that select, add or number lines.
CONFLICTS = (
    "append",
    "diff",
    "emphasize-lines",
    "end-at",
    "end-before",
    "lineno-match",
    "lineno-start",
    "lines",
    "prepend",
    "pyobject",
    "start-after",
    "start-at")
# The options that are about the node at a path.
PATH_OPTIONS = ("context",)


def _join(path):
    """A path that goes on over more lines, as one."""
    steps = [line.strip() for line in path.splitlines() if line.strip()]
    return "".join(
        step if not i or step.startswith(("[", ".")) else "." + step
        for i, step in enumerate(steps))


def _paths(value):
    """Paths, one to a line, each of which can go on over lines that are indented more."""
    lines = [line for line in value.splitlines() if line.strip()]
    if not lines:
        return []
    indent = min(len(line) - len(line.lstrip()) for line in lines)
    paths = []
    for line in lines:
        if len(line) - len(line.lstrip()) == indent:
            paths.append([])
        paths[-1].append(line)
    return [_join("\n".join(path)) for path in paths]


def _span(first, last):
    return str(first) if first == last else "%s-%s" % (first, last)


class YAMLInclude(LiteralInclude):
    option_spec = dict(
        LiteralInclude.option_spec,
        **{
            "context": directives.nonnegative_int,
            "document": directives.nonnegative_int,
            "emphasize": directives.unchanged_required,
            "no-caption": directives.flag,
            "no-linenos": directives.flag,
            "path": directives.unchanged_required})

    def run(self):
        if not self.state.document.settings.file_insertion_enabled:
            # Nothing is to be read: `literalinclude` warns that it is disabled.
            return super().run()
        if "no-caption" in self.options and "caption" in self.options:
            self._fail("`caption` cannot be used with `no-caption`")
        if "no-linenos" in self.options and "linenos" in self.options:
            self._fail("`linenos` cannot be used with `no-linenos`")
        self.options.setdefault("language", "yaml")
        numbered = (
            "linenos" in self.options
            or (self.config.yaml_include_linenos and "no-linenos" not in self.options))
        if "path" in self.options:
            self._include_path(numbered)
        else:
            used = [option for option in PATH_OPTIONS if option in self.options]
            if used:
                self._fail("`%s` can only be used with `path`" % "`, `".join(used))
            if "emphasize" in self.options:
                self._emphasize_file()
            elif "document" in self.options:
                self._fail("`document` can only be used with `path` or `emphasize`")
            if numbered:
                self.options["linenos"] = True
                if self._numbers_match():
                    self.options["lineno-match"] = True
        captioned = (
            "caption" in self.options
            or "no-caption" in self.options
            or not self.config.yaml_include_caption)
        if not captioned:
            self.options["caption"] = ":download:`%s <%s>`" % (
                os.path.basename(self.arguments[0]), self.arguments[0])
        return super().run()

    def _numbers_match(self):
        """Whether Sphinx can number the lines of a file as they are in it."""
        if any(option in self.options
               for option in ("append", "diff", "lineno-match", "lineno-start", "prepend")):
            return False
        if "lines" not in self.options:
            return True
        # Sphinx can, where the lines selected follow on from each other (eg `3,4`).
        spec = self.options["lines"]
        try:
            numbers = parselinenos(
                spec, max([int(n) for n in re.findall(r"\d+", spec)] or [0]) + 1)
        except ValueError:
            return False
        return all(numbers[0] + i == n for i, n in enumerate(numbers))

    def _fail(self, message):
        source, line = self.state_machine.get_source_and_line(self.lineno)
        raise ExtensionError(
            "%s:%s: yamlinclude of %s: %s" % (source, line, self.arguments[0], message))

    def _read(self, option):
        conflicts = [option for option in CONFLICTS if option in self.options]
        if conflicts:
            self._fail("`%s` cannot be used with `%s`" % ("`, `".join(conflicts), option))
        _, filename = self.env.relfn2path(self.arguments[0])
        try:
            encoding = self.options.get("encoding", self.config.source_encoding)
            with open(filename, encoding=encoding) as f:
                return f.read()
        except (OSError, UnicodeError) as e:
            self._fail("cannot read the file: %s" % e)

    def _emphasize_file(self):
        """The whole file, with the nodes at the paths of `emphasize` emphasized."""
        text = self._read("emphasize")
        document = self.options.get("document", 0)
        try:
            emphasized = [
                resolve(text, path, document)
                for path in _paths(self.options["emphasize"])]
        except YAMLPathError as e:
            self._fail(str(e))
        self.options["emphasize-lines"] = ",".join(
            _span(lines.start, lines.end) for lines in emphasized)

    def _include_path(self, numbered):
        text = self._read("path")
        path = _join(self.options["path"])
        document = self.options.get("document", 0)
        try:
            node = resolve(text, path, document)
            emphasized = [
                resolve(
                    text,
                    path + ("" if relative.startswith("[") else ".") + relative,
                    document)
                for relative
                in _paths(self.options.get("emphasize", ""))]
        except YAMLPathError as e:
            self._fail(str(e))
        context = self.options.get("context", self.config.yaml_include_context)
        first = max(1, node.start - context)
        last = min(len(text.splitlines()), node.end + context)
        self.options["lines"] = _span(first, last)
        if numbered:
            self.options["lineno-match"] = True
        if context and not emphasized:
            emphasized = [node]
        if emphasized:
            # These are counted from the first of the lines that are included.
            self.options["emphasize-lines"] = ",".join(
                _span(lines.start - first + 1, lines.end - first + 1) for lines in emphasized)
