"""Resolve a path to a node of a YAML file, to the lines of the file that the node is on.

A path is a series of steps from the root of the document:

- `key`: the value of a key of a mapping, with the line of the key itself. Keys follow each
  other with a `.`, and are quoted (`"` or `'`) if they contain any of `.[]=` or quotes. In
  quotes, a `\\` is before a quote of the same kind, or another `\\`.
- `[N]`: an item of a sequence, by its index (from `0`, or from the end if negative).
- `[key=value]`: the item of a sequence of mappings that has that value for the key. It is an
  error if more than one item does. The value only has to be quoted if it has a `]` or quotes.

eg `static_resources.listeners[name=listener_0].filter_chains[0].filters[0]`, or
`typed_per_filter_config."envoy.filters.http.lua"`.

An alias (`*anchor`) is the line that it is on, and not the lines of its anchor. It can be
matched by what its anchor has (`[key=value]`), but a path cannot go on into it. The keys of a
mapping are those that it has itself, and not any that are merged into it (`<<`).
"""

import re
from typing import NamedTuple

import yaml


class YAMLPathError(Exception):
    pass


class _Alias(yaml.ScalarNode):
    """An alias, where it is used: `target` is the node of its anchor."""

    def __init__(self, target, start_mark, end_mark):
        super().__init__("alias", "", start_mark, end_mark)
        self.target = target


class _Loader(yaml.SafeLoader):
    """Composes an alias as a node of its own, as the node of its anchor is elsewhere."""

    def compose_node(self, parent, index):
        if not self.check_event(yaml.AliasEvent):
            return super().compose_node(parent, index)
        event = self.peek_event()
        return _Alias(super().compose_node(parent, index), event.start_mark, event.end_mark)


class Lines(NamedTuple):
    """The lines that a node is on, counted from 1, and inclusive."""
    start: int
    end: int


_BARE = r"[^.\[\]=\"']+"
_QUOTED = r"\"(?:[^\"\\]|\\.)*\"|'(?:[^'\\]|\\.)*'"
_NAME = r"(?:%s|%s)" % (_QUOTED, _BARE)
# The value to match can have a `.` in it without being quoted.
_VALUE = r"(?:%s|[^\]\"']+)" % _QUOTED
_STEP_RE = re.compile(
    r"\[(?P<index>-?\d+)\]"
    r"|\[(?P<match_key>%s)=(?P<match_value>%s)\]"
    r"|(?P<dot>\.)?(?P<key>%s)" % (_NAME, _VALUE, _NAME))


# Line breaks to YAML or to Python, other than `\n` and `\r\n`.
_OTHER_BREAKS_RE = re.compile("\r(?!\n)|[\x0b\x0c\x1c\x1d\x1e\x85\u2028\u2029]")


def _unquote(name):
    if len(name) > 1 and name[0] == name[-1] and name[0] in "\"'":
        return re.sub(r"\\(.)", r"\1", name[1:-1])
    return name.strip()


def parse(path):
    """The steps of a path: `("key", name)`, `("index", n)` or `("match", key, value)`."""
    steps = []
    pos = 0
    path = path.strip()
    if not path:
        raise YAMLPathError("the path is empty")
    while pos < len(path):
        matched = _STEP_RE.match(path, pos)
        if not matched:
            raise YAMLPathError("cannot parse the path at `%s`" % path[pos:])
        if matched.group("index") is not None:
            steps.append(("index", int(matched.group("index"))))
        elif matched.group("match_key") is not None:
            steps.append((
                "match",
                _unquote(matched.group("match_key")),
                _unquote(matched.group("match_value"))))
        else:
            # A key follows another step with a `.`, and only starts the path without one.
            if bool(matched.group("dot")) != bool(steps):
                raise YAMLPathError("cannot parse the path at `%s`" % path[pos:])
            steps.append(("key", _unquote(matched.group("key"))))
        pos = matched.end()
    return steps


def _describe(steps):
    path = ""
    for step in steps:
        if step[0] == "key":
            name = step[1]
            if re.search(r"[.\[\]=\"'\\]", name):
                name = '"%s"' % re.sub(r'(["\\])', r"\\\1", name)
            path += (".%s" % name) if path else name
        elif step[0] == "index":
            path += "[%s]" % step[1]
        else:
            path += "[%s=%s]" % step[1:]
    return path or "the document"


def _is_block_scalar(node):
    return isinstance(node, yaml.ScalarNode) and node.style in ("|", ">")


def _is_empty(node):
    """Whether a node is a value that is not there at all, eg of `key:`."""
    return (
        isinstance(node, yaml.ScalarNode)
        and not isinstance(node, _Alias)
        and node.style is None
        and not node.value
        and node.start_mark.index == node.end_mark.index)


def _last_line(node, text, owner=None):
    """The (0-based) line that a node ends on.

    The end of a block collection is where the token after it is, which can be some way
    after the last of its content: its end is that of its last child instead. A value that
    is not there can be marked as where the next token is too: it ends on the line that
    what it is the value of (`owner`) ends on.
    """
    if isinstance(node, yaml.CollectionNode) and not node.flow_style and node.value:
        last = node.value[-1]
        if isinstance(node, yaml.MappingNode):
            return _last_line(last[1], text, _last_line(last[0], text))
        return _last_line(last, text)
    if owner is not None and _is_empty(node):
        return owner
    end = node.end_mark
    if _is_block_scalar(node):
        # A block scalar is scanned to the start of whatever follows it, unless it is the
        # last thing in a file that has no newline at its end.
        if not (end.index >= len(text) and not text.endswith("\n")):
            return end.line - 1
    return end.line


def _block_header(text, index):
    """Where the header of a block scalar (eg `|+`) is, and what it is, after any anchor, tag and
    comments that the node starts with (which can be on lines of their own)."""
    while index < len(text):
        char = text[index]
        if char.isspace():
            index += 1
        elif char == "#":
            index = text.find("\n", index)
            if index < 0:
                return None
        elif char in "&!":
            while index < len(text) and not text[index].isspace():
                index += 1
        elif char in "|>":
            end = text.find("\n", index)
            return index, text[index:end if end >= 0 else len(text)].split("#", 1)[0]
        else:
            return None
    return None


def _last_block(node):
    """The block scalar that a node ends with, if it ends with one."""
    if isinstance(node, yaml.CollectionNode) and not node.flow_style and node.value:
        last = node.value[-1]
        return _last_block(last[1] if isinstance(node, yaml.MappingNode) else last)
    return node if _is_block_scalar(node) else None


def _keeps(node, text):
    """Whether a node ends with a block scalar that keeps the blank lines after it (`|+`)."""
    block = _last_block(node)
    header = block and _block_header(text, block.start_mark.index)
    return bool(header) and "+" in header[1]


def _tail(node, text, lines, start, end):
    """The last line of a node, less the blank lines at its end.

    A block scalar that a node ends with can have lines at its end with only spaces in them,
    which are content of it where there are more of them than it is indented by."""
    block = _last_block(node)
    header = block and _block_header(text, block.start_mark.index)
    indent = None
    if header:
        if any(char.isdigit() for char in header[1]):
            # How far it is indented is set by the header: none of its lines are left out.
            return end
        first = text.count("\n", 0, header[0]) + 1
        # Any character but a space is content of it (eg a tab), as is a space past its indent.
        content = [line for line in lines[first:end + 1] if line.rstrip("\r").strip(" ")]
        indent = (len(content[0]) - len(content[0].lstrip(" "))) if content else None
    while end > start and not lines[end].strip():
        if indent is not None and (
                lines[end].rstrip("\r").strip(" ")
                or len(lines[end].rstrip("\r")) > indent):
            break
        end -= 1
    return end


def _scalar(node):
    if isinstance(node, _Alias):
        return _scalar(node.target)
    return node.value if isinstance(node, yaml.ScalarNode) else None


def _indicator_line(node, first, indicator, text):
    """The (0-based) line of the indicator (`-` of an item, or `?` of a key) that a node in a
    block collection comes after, which can be on a line before it (eg with a comment after it,
    or with nothing after it). `first` is the first line that it can be on."""
    line = node.start_mark.line
    lines = text.split("\n")
    for number in range(line, first - 1, -1):
        text_line = lines[number]
        column = len(text_line) - len(text_line.lstrip(" "))
        # A line can start with more than one indicator, eg `- ? key` (a compact collection).
        while (column < len(text_line) and text_line[column] in "-?:"
                and text_line[column + 1:column + 2] in ("", " ", "\t", "\r")):
            if text_line[column] == indicator and (
                    number < line or column < node.start_mark.column):
                return number
            column += 1
            while column < len(text_line) and text_line[column] in " \t":
                column += 1
    return line


def _item_line(sequence, index, text):
    """The (0-based) line that an item starts on: that of its `-`."""
    item = sequence.value[index]
    if sequence.flow_style:
        return item.start_mark.line
    first = (
        sequence.start_mark.line if index == 0
        else _last_line(sequence.value[index - 1], text) + 1)
    return _indicator_line(item, first, "-", text)


def _key_line(mapping, index, text):
    """The (0-based) line that a key starts on: that of its `?`, where it has one."""
    key = mapping.value[index][0]
    if mapping.flow_style:
        return key.start_mark.line
    first = (
        mapping.start_mark.line if index == 0
        else _last_line(mapping.value[index - 1][1], text,
                        _last_line(mapping.value[index - 1][0], text)) + 1)
    return _indicator_line(key, first, "?", text)


def _step(node, step, done, text):
    """The node that a step from a node leads to, the (0-based) line that it starts on, and
    the line that what it is the value of ends on (for a value that is not there)."""
    where = _describe(done)
    if isinstance(node, _Alias):
        raise YAMLPathError(
            "`%s` is an alias: what it has is where its anchor is, and not there" % where)
    if step[0] == "key":
        if not isinstance(node, yaml.MappingNode):
            raise YAMLPathError("`%s` is not a mapping, so has no key `%s`" % (where, step[1]))
        found = [i for i, (key, _) in enumerate(node.value) if _scalar(key) == step[1]]
        if len(found) > 1:
            raise YAMLPathError("`%s` has %s keys `%s`" % (where, len(found), step[1]))
        if found:
            key, value = node.value[found[0]]
            return value, _key_line(node, found[0], text), _last_line(key, text)
        raise YAMLPathError(
            "`%s` has no key `%s` (it has: %s)"
            % (where, step[1], ", ".join(str(_scalar(k)) for k, _ in node.value)))
    if not isinstance(node, yaml.SequenceNode):
        raise YAMLPathError(
            "`%s` is not a sequence, so has no item `%s`" % (where, _describe([step])))
    if step[0] == "index":
        try:
            item = node.value[step[1]]
        except IndexError:
            raise YAMLPathError(
                "`%s` has no item %s (it has %s)" % (where, step[1], len(node.value)))
        line = _item_line(node, step[1] % len(node.value), text)
        return item, line, line
    found = [
        item for item in node.value
        if isinstance(getattr(item, "target", item), yaml.MappingNode) and any(
            _scalar(key) == step[1] and _scalar(value) == step[2]
            for key, value in getattr(item, "target", item).value)]
    if not found:
        raise YAMLPathError("`%s` has no item with `%s: %s`" % (where, step[1], step[2]))
    if len(found) > 1:
        raise YAMLPathError(
            "`%s` has %s items with `%s: %s`" % (where, len(found), step[1], step[2]))
    line = _item_line(node, [id(item) for item in node.value].index(id(found[0])), text)
    return found[0], line, line


def resolve(text, path, document=0):
    """The lines of the YAML that the node at the path is on."""
    if _OTHER_BREAKS_RE.search(text):
        # YAML and Sphinx do not count these as lines in the same way.
        raise YAMLPathError("the file has line breaks that are not newlines")
    try:
        documents = list(yaml.compose_all(text, Loader=_Loader))
    except yaml.YAMLError as e:
        raise YAMLPathError("the YAML cannot be parsed: %s" % e)
    if document >= len(documents) or documents[document] is None:
        raise YAMLPathError(
            "there is no document %s (there are %s)" % (document, len(documents)))
    node = documents[document]
    start = owner = node.start_mark.line
    done = []
    for step in parse(path):
        node, start, owner = _step(node, step, done, text)
        done.append(step)
    lines = text.split("\n")
    end = max(start, min(_last_line(node, text, owner), len(lines) - 1))
    if _keeps(node, text):
        # The blank lines are part of the scalar: all but the one that only ends the file.
        if end == len(lines) - 1 and not lines[end]:
            end = max(start, end - 1)
        return Lines(start + 1, end + 1)
    return Lines(start + 1, _tail(node, text, lines, start, end) + 1)
