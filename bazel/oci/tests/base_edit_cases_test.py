"""Tests the `oci_base_edit` script on image layouts that are created here.

For what the rule (`:base_edit`, `:base_edit_remove`) can not test: the edits that fail the build,
and layers that are not as tools write them.
"""

import gzip
import hashlib
import io
import json
import os
import pathlib
import subprocess
import sys
import tarfile
import tempfile
import unittest

SCRIPT, JQ, TAR = (os.path.abspath(sys.argv.pop(1)) for _ in range(3))

PASSWD = """root:x:0:0:root:/root:/bin/bash
ubuntu:x:1000:1000:Ubuntu:/home/ubuntu:/bin/bash
builder:x:1001:1001::/home/builder:/bin/bash
"""
GROUP = """root:x:0:
shadow:x:42:
ubuntu:x:1000:
builder:x:1001:
"""
SHADOW = """root:*:20000:0:99999:7:::
ubuntu:!:20000:0:99999:7:::
builder:!:20000:0:99999:7:::
"""
GSHADOW = """root:*::
shadow:*::
ubuntu:!::
builder:!::
"""


def base(passwd=PASSWD, group=GROUP, shadow=SHADOW, gshadow=GSHADOW):
    """The entries of a base layer, with the homes of `ubuntu` and `builder`."""
    return [
        ("etc", "d", 0, None),
        ("etc/passwd", "f", 0, passwd),
        ("etc/group", "f", 0, group),
        ("etc/shadow", "f", 0, shadow),
        ("etc/gshadow", "f", 0, gshadow),
        ("home", "d", 0, None),
        ("home/ubuntu", "d", 1000, None),
        ("home/builder", "d", 1001, None),
    ]


def remove(*names, home=True):
    return dict(remove_users=[dict(name=name, remove_home=home) for name in names])


class Layout:
    """An OCI image layout of the layers, each a list of `(name, type, uid, content)` entries.

    The type is `d` (directory), `f` (file) or `l` (symlink, with its target as content).
    """

    def __init__(self, path, layers):
        self.path = pathlib.Path(path)
        self.blobs = self.path / "blobs" / "sha256"
        self.blobs.mkdir(parents=True)
        layers = [self.layer(entries) for entries in layers]
        config = self.blob(
            json.dumps(
                dict(
                    architecture="amd64",
                    config={},
                    os="linux",
                    rootfs=dict(diff_ids=[layer[0] for layer in layers], type="layers"))))
        manifest = self.blob(
            json.dumps(
                dict(
                    config=dict(
                        mediaType="application/vnd.oci.image.config.v1+json",
                        digest=config[0],
                        size=config[1]),
                    layers=[
                        dict(
                            mediaType="application/vnd.oci.image.layer.v1.tar+gzip",
                            digest=layer[1],
                            size=layer[2]) for layer in layers
                    ],
                    mediaType="application/vnd.oci.image.manifest.v1+json",
                    schemaVersion=2)))
        (self.path / "index.json").write_text(
            json.dumps(
                dict(
                    manifests=[
                        dict(
                            mediaType="application/vnd.oci.image.manifest.v1+json",
                            digest=manifest[0],
                            size=manifest[1])
                    ],
                    mediaType="application/vnd.oci.image.index.v1+json",
                    schemaVersion=2)))
        (self.path / "oci-layout").write_text(json.dumps(dict(imageLayoutVersion="1.0.0")))

    def blob(self, data):
        if isinstance(data, str):
            data = data.encode()
        digest = hashlib.sha256(data).hexdigest()
        (self.blobs / digest).write_bytes(data)
        return f"sha256:{digest}", len(data)

    def layer(self, entries):
        raw = io.BytesIO()
        with tarfile.open(fileobj=raw, mode="w", format=tarfile.PAX_FORMAT) as tar:
            for name, kind, uid, content in entries:
                info = tarfile.TarInfo(name)
                info.uid = info.gid = uid
                info.mode = 0o755 if kind == "d" else 0o644
                if kind == "d":
                    info.type = tarfile.DIRTYPE
                    tar.addfile(info)
                elif kind == "l":
                    info.type = tarfile.SYMTYPE
                    info.linkname = content
                    tar.addfile(info)
                else:
                    data = content.encode()
                    info.size = len(data)
                    tar.addfile(info, io.BytesIO(data))
        compressed = io.BytesIO()
        with gzip.GzipFile(fileobj=compressed, mode="wb", mtime=0) as f:
            f.write(raw.getvalue())
        return (f"sha256:{hashlib.sha256(raw.getvalue()).hexdigest()}", *self.blob(compressed.getvalue()))


class BaseEditCasesTest(unittest.TestCase):

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)

    def run_script(self, layers, **spec):
        """Run the script on the layers, returning the result, and the path of its output."""
        tmp = pathlib.Path(tempfile.mkdtemp(dir=self.tmp.name))
        layout = Layout(tmp / "layout", layers)
        spec = dict(dict(users=[], groups=[], remove_users=[], remove_groups=[]), **spec)
        (tmp / "spec.json").write_text(json.dumps(spec))
        (tmp / "tmp").mkdir()
        result = subprocess.run(
            ["bash", SCRIPT, layout.path, tmp / "spec.json", tmp / "out.tar"],
            env=dict(os.environ, JQ=JQ, TAR=TAR, TMPDIR=str(tmp / "tmp")),
            capture_output=True,
            text=True)
        # The work directory is removed.
        self.assertEqual(list((tmp / "tmp").iterdir()), [])
        return result, tmp / "out.tar"

    def edit(self, layers, **spec):
        """The names of the layer, and the contents of its files."""
        result, out = self.run_script(layers, **spec)
        self.assertEqual(result.returncode, 0, result.stderr)
        with tarfile.open(out) as tar:
            members = tar.getmembers()
            return (
                sorted(m.name.removeprefix("./").rstrip("/") for m in members), {
                    m.name.removeprefix("./"): tar.extractfile(m).read().decode()
                    for m in members
                    if m.isfile()
                })

    def assert_fails(self, error, layers, **spec):
        result, out = self.run_script(layers, **spec)
        self.assertNotEqual(result.returncode, 0, "The edit did not fail")
        self.assertIn(error, result.stderr)
        self.assertFalse(out.exists())

    # Symlinks in the image

    def test_add_home_through_symlink(self):
        self.assert_fails(
            "Home of app (/home/app) is through a symlink in the image: /home",
            [[("etc", "d", 0, None), ("etc/passwd", "f", 0, PASSWD), ("data", "d", 0, None),
              ("home", "l", 0, "data")]],
            users=[dict(name="app", gid=0)])

    def test_add_files_through_symlink(self):
        self.assert_fails(
            "etc is a symlink in the image",
            [[("usr", "d", 0, None), ("usr/etc", "d", 0, None), ("usr/etc/passwd", "f", 0, PASSWD),
              ("etc", "l", 0, "usr/etc")]],
            users=[dict(name="app", gid=0)])

    def test_add_subid_symlink(self):
        # The sub id files are only read (so checked) for removals.
        names, _ = self.edit(
            [base() + [("etc/subuid", "l", 0, "/dev/null"), ("etc/subgid", "d", 0, None)]],
            users=[dict(name="app", gid=0, create_home=False)])
        self.assertEqual(names, ["etc/group", "etc/gshadow", "etc/passwd", "etc/shadow"])
        self.assert_fails(
            "etc/subuid is a symlink in the image",
            [base() + [("etc/subuid", "l", 0, "/dev/null")]], **remove("ubuntu"))

    def test_remove_home_through_symlink(self):
        self.assert_fails(
            "Home of ubuntu (/home/ubuntu) can not be removed: /home is a symlink in the image", [[
                e for e in base() if not e[0].startswith("home")
            ] + [("data", "d", 0, None), ("data/ubuntu", "d", 1000, None), ("home", "l", 0, "data")]],
            **remove("ubuntu"))

    def test_remove_home_symlink(self):
        self.assert_fails(
            "/home/ubuntu is a symlink in the image",
            [[e for e in base() if e[0] != "home/ubuntu"] + [("home/ubuntu", "l", 1000, "/etc")]],
            **remove("ubuntu"))

    # Parents that a later layer replaces

    def test_parent_replaced_files(self):
        user = dict(name="app", gid=0, create_home=False)
        self.assert_fails(
            "etc is not a directory in the image (etc/passwd can not be edited)",
            [base(), [("etc", "f", 0, "")]],
            users=[user])
        # The files of the lower layers are not in the image.
        _, files = self.edit(
            [base(), [("etc", "f", 0, "")], [("etc", "d", 0, None), ("etc/group", "f", 0, GROUP)]],
            users=[user])
        self.assertEqual(files["etc/passwd"], "app:x:100:0::/home/app:/usr/sbin/nologin\n")
        self.assertEqual(files["etc/group"], GROUP)

    def test_parent_replaced_add_home(self):
        user = dict(name="app", gid=0)
        self.assert_fails(
            "Home of app (/home/app) is in /home, which is not a directory in the image",
            [base(), [("home", "f", 0, "")]],
            users=[user])
        self.assert_fails(
            "Home of app (/home/builder/app) is in /home/builder, which is not a directory in the image",
            [base(), [("home/builder", "f", 0, "")]],
            users=[dict(user, home="/home/builder/app")])
        # The directories that are no longer in the image are added.
        names, _ = self.edit(
            [base(), [("home", "f", 0, "")], [("srv", "d", 0, None), ("home", "d", 0, None)]],
            users=[dict(user, home="/home/builder/app")])
        self.assertEqual([n for n in names if n.startswith("home")], ["home/builder", "home/builder/app"])

    def test_parent_replaced_remove_home(self):
        # The parent is replaced with a file, and then with a directory again: the home is not
        # in the image, or is without an entry of its own.
        layers = [base(), [("home", "f", 0, "")], [("home", "d", 0, None)]]
        names, _ = self.edit(layers, **remove("ubuntu"))
        self.assertEqual(names, ["etc/group", "etc/gshadow", "etc/passwd", "etc/shadow"])
        layers[2].append(("home/ubuntu/new", "f", 1000, ""))
        self.assert_fails("it is not a dir entry of the image layers (no entry)", layers, **remove("ubuntu"))
        # As a symlink.
        layers[1] = [("home", "l", 0, "/srv")]
        self.assert_fails("it is not a dir entry of the image layers (no entry)", layers, **remove("ubuntu"))

    def test_file_entry_names(self):
        # Entries are not always named as paths from the root of the image: the files are read
        # (so their entries are kept) whatever their names.
        for name in ["etc/passwd", "./etc/passwd", "/etc/passwd", "etc//passwd", "././etc/./passwd"]:
            with self.subTest(name=name):
                _, files = self.edit(
                    [[e for e in base() if e[0] != "etc/passwd"] + [(name, "f", 0, PASSWD)]],
                    users=[dict(name="app", gid=0, create_home=False)])
                self.assertEqual(
                    files["etc/passwd"], PASSWD + "app:x:100:0::/home/app:/usr/sbin/nologin\n")

    # Homes that are not removed

    def test_remove_home_not_owned(self):
        self.assert_fails(
            "Home of ubuntu (/home/ubuntu) can not be removed: it is not owned by the user (0)",
            [[e for e in base() if e[0] != "home/ubuntu"] + [("home/ubuntu", "d", 0, None)]],
            **remove("ubuntu"))

    def test_remove_home_large_uid(self):
        # Ids are not compared as numbers, which wrap.
        uid = 2**64 + 1000
        self.assert_fails(
            "it is not owned by the user (1000)",
            [base(passwd=PASSWD.replace("ubuntu:x:1000:", f"ubuntu:x:{uid}:"))], **remove("ubuntu"))

    def test_remove_home_implied(self):
        # The directory is only in the image as the parent of an entry: its owner is not known.
        self.assert_fails(
            "it is not a dir entry of the image layers (no entry)", [[
                e for e in base() if e[0] != "home/ubuntu"
            ] + [("home/ubuntu/.profile", "f", 1000, "")]], **remove("ubuntu"))

    def test_remove_home_not_directory(self):
        self.assert_fails(
            "it is not a dir entry of the image layers (file 1000)",
            [[e for e in base() if e[0] != "home/ubuntu"] + [("home/ubuntu", "f", 1000, "")]],
            **remove("ubuntu"))

    def test_remove_home_parent_replaced(self):
        # A later layer replaces the parent with a file: the home is not in the image.
        names, _ = self.edit([base(), [("home", "f", 0, "")]], **remove("ubuntu"))
        self.assertEqual(names, ["etc/group", "etc/gshadow", "etc/passwd", "etc/shadow"])

    def test_remove_home_recreated(self):
        # A later layer removes the home, and adds to it again (so without an entry of its own).
        self.assert_fails(
            "it is not a dir entry of the image layers (no entry)",
            [base(), [("home/.wh.ubuntu", "f", 0, ""), ("home/ubuntu/.profile", "f", 1000, "")]],
            **remove("ubuntu"))

    def test_remove_home_of_other_user(self):
        for home in ["/home/ubuntu", "/home/ubuntu/builder", "/home//ubuntu", "/home/./ubuntu/"]:
            with self.subTest(home=home):
                self.assert_fails(
                    "Home of ubuntu (/home/ubuntu) can not be removed: it is, or contains, the home of builder",
                    [base(passwd=PASSWD.replace("/home/builder", home))], **remove("ubuntu"))
        self.assert_fails(
            "the home of builder (/home/x/../ubuntu) is not a canonical path",
            [base(passwd=PASSWD.replace("/home/builder", "/home/x/../ubuntu"))], **remove("ubuntu"))

    def test_remove_home_not_canonical(self):
        for home in ["/", "", "home/ubuntu", "/home/../etc", "/home//ubuntu"]:
            with self.subTest(home=home):
                self.assert_fails(
                    "Home of ubuntu can not be removed (not a canonical absolute path, other than /)",
                    [base(passwd=PASSWD.replace("/home/ubuntu", home))], **remove("ubuntu"))

    def test_remove_home_contains_files(self):
        self.assert_fails(
            "Home of ubuntu (/etc) can not be removed: it contains /etc/passwd",
            [base(passwd=PASSWD.replace("/home/ubuntu", "/etc"))], **remove("ubuntu"))

    def test_remove_mail_spool(self):
        spool = [("var", "d", 0, None), ("var/mail", "d", 0, None)]
        self.assert_fails(
            "Mail spool of ubuntu (/var/mail/ubuntu) can not be removed: it is not owned by the user (1001)",
            [base() + spool + [("var/mail/ubuntu", "f", 1001, "")]], **remove("ubuntu"))
        self.assert_fails(
            "Mail spool of ubuntu (/var/mail/ubuntu) can not be removed: it is not a file entry",
            [base() + spool + [("var/mail/ubuntu", "d", 1000, None)]], **remove("ubuntu"))
        names, _ = self.edit(
            [base() + [("var", "d", 0, None), ("var/spool", "d", 0, None), ("var/spool/mail", "d", 0, None),
                       ("var/spool/mail/ubuntu", "f", 1000, "")]], **remove("ubuntu"))
        self.assertIn("var/spool/mail/.wh.ubuntu", names)

    # Homes that are removed

    def test_remove_home_absent(self):
        # As `userdel`, which only warns.
        names, files = self.edit([[e for e in base() if e[0] != "home/ubuntu"]], **remove("ubuntu"))
        self.assertEqual(names, ["etc/group", "etc/gshadow", "etc/passwd", "etc/shadow"])
        self.assertNotIn("ubuntu", files["etc/passwd"])

    def test_remove_home_kept(self):
        names, _ = self.edit([base()], **remove("ubuntu", home=False))
        self.assertEqual(names, ["etc/group", "etc/gshadow", "etc/passwd", "etc/shadow"])

    def test_remove_home_entry_names(self):
        # Entries are not always named as paths from the root of the image.
        for name in ["./home/ubuntu/", "/home/ubuntu", "home//ubuntu", "./home/./ubuntu"]:
            with self.subTest(name=name):
                names, _ = self.edit(
                    [[e for e in base() if e[0] != "home/ubuntu"] + [(name, "d", 1000, None)]],
                    **remove("ubuntu"))
                self.assertIn("home/.wh.ubuntu", names)

    def test_remove_home_top_level(self):
        names, _ = self.edit(
            [base(passwd=PASSWD.replace("/home/ubuntu", "/app")) + [("app", "d", 1000, None)]],
            **remove("ubuntu"))
        self.assertIn(".wh.app", names)

    def test_remove_home_other_whiteouts(self):
        # Whiteouts of other paths, with spaces, and of paths that the home name starts.
        layers = [
            base(), [("home/.wh.ubuntu bak", "f", 0, ""), ("home/.wh.ubu", "f", 0, ""),
                     ("home/builder/.wh..wh..opq", "f", 0, "")]
        ]
        names, _ = self.edit(layers, **remove("ubuntu"))
        self.assertIn("home/.wh.ubuntu", names)

    def test_remove_home_replaced(self):
        # A later layer replaces the home (which is removed with its contents) with its own.
        layers = [
            [e for e in base() if e[0] != "home/ubuntu"] + [("home/ubuntu", "d", 0, None)],
            [("home/.wh.ubuntu", "f", 0, ""), ("home/ubuntu", "d", 1000, None)],
        ]
        names, _ = self.edit(layers, **remove("ubuntu"))
        self.assertIn("home/.wh.ubuntu", names)

    def test_remove_homes_nested(self):
        # Only the outer home has a whiteout, in either order.
        passwd = PASSWD.replace("/home/builder", "/home/ubuntu/builder")
        layers = [[e for e in base(passwd=passwd) if e[0] != "home/builder"]
                  + [("home/ubuntu/builder", "d", 1001, None)]]
        for names in [("ubuntu", "builder"), ("builder", "ubuntu")]:
            with self.subTest(names=names):
                members, files = self.edit(layers, **remove(*names))
                self.assertEqual([m for m in members if ".wh." in m], ["home/.wh.ubuntu"])
                self.assertEqual(files["etc/passwd"].splitlines(), ["root:x:0:0:root:/root:/bin/bash"])

    def test_remove_home_of_removed_user(self):
        # The home of another user that is removed (without its home) does not keep it, in
        # either order.
        passwd = PASSWD.replace("/home/builder", "/home/ubuntu")
        for users in [[dict(name="ubuntu", remove_home=True), dict(name="builder")],
                      [dict(name="builder"), dict(name="ubuntu", remove_home=True)]]:
            with self.subTest(users=users):
                names, _ = self.edit([base(passwd=passwd)], remove_users=users)
                self.assertIn("home/.wh.ubuntu", names)

    def test_add_home_in_removed(self):
        for home in ["/home/ubuntu", "/home/ubuntu/app"]:
            with self.subTest(home=home):
                self.assert_fails(
                    f"Home of app ({home}) is removed (/home/ubuntu) in this layer",
                    [base()],
                    users=[dict(name="app", gid=0, home=home)],
                    **remove("ubuntu"))
        # The home is not created.
        names, files = self.edit(
            [base()], users=[dict(name="app", gid=0, home="/home/ubuntu", create_home=False)], **remove("ubuntu"))
        self.assertIn("home/.wh.ubuntu", names)
        self.assertNotIn("home/ubuntu", names)
        self.assertIn("app:x:100:0::/home/ubuntu:/usr/sbin/nologin", files["etc/passwd"].splitlines())

    # Users and groups

    def test_remove_user_group(self):
        # The group of the user is kept where it has another use.
        cases = [
            # Removed.
            (PASSWD, GROUP, None),
            # The primary group of another user.
            (PASSWD.replace("builder:x:1001:1001:", "builder:x:1001:01000:"), GROUP, "ubuntu:x:1000:"),
            # With another member.
            (PASSWD, GROUP.replace("ubuntu:x:1000:", "ubuntu:x:1000:ubuntu,builder"), "ubuntu:x:1000:builder"),
            # Not the group of the user.
            (PASSWD.replace("ubuntu:x:1000:1000:", "ubuntu:x:1000:0:"), GROUP, "ubuntu:x:1000:"),
        ]
        for passwd, group, kept in cases:
            with self.subTest(passwd=passwd, group=group):
                _, files = self.edit([base(passwd=passwd, group=group)], **remove("ubuntu"))
                self.assertEqual(
                    [line for line in files["etc/group"].splitlines() if line.startswith("ubuntu:")],
                    [kept] if kept else [])
                self.assertEqual("ubuntu:!::" in files["etc/gshadow"].splitlines(), bool(kept))

    def test_remove_lines_kept(self):
        # The other entries are kept as they are, whatever is in them.
        passwd = (
            "root:x:0:0:root:/root:/bin/bash\n"
            "ubuntu2:x:0100:0100::/home/ubuntu2:\n"
            "# ubuntu\n"
            "short\n"
            "ubuntu:x:1000:1000:Ubuntu:/home/ubuntu:/bin/bash\n"
            "+ubuntu::::::")
        group = (
            "root:x:0:\n"
            "shadow:x:42:\n"
            "a:x:5:ubuntu2,xubuntu,ubuntu,ubuntux\n"
            "b:x:6:ubuntu2\n"
            "c:x:7:,ubuntu2,,\n"
            "d:x:8\n"
            "ubuntu:x:1000:\n")
        _, files = self.edit([base(passwd=passwd, group=group)], **remove("ubuntu", home=False))
        self.assertEqual(
            files["etc/passwd"], passwd.replace("ubuntu:x:1000:1000:Ubuntu:/home/ubuntu:/bin/bash\n", "") + "\n")
        self.assertEqual(
            files["etc/group"],
            group.replace("xubuntu,ubuntu,ubuntux", "xubuntu,ubuntux").replace("ubuntu:x:1000:\n", ""))

    def test_remove_user_fails(self):
        self.assert_fails("User app (to remove) is not in the image", [base()], **remove("app"))
        self.assert_fails(
            "User ubuntu (to remove) is not in the image", [base()], **remove("ubuntu", "ubuntu"))
        self.assert_fails(
            "User ubuntu (to remove) has more than one entry in the image",
            [base(passwd=PASSWD + "ubuntu:x:1002:1002::/home/other:/bin/sh\n")], **remove("ubuntu"))
        self.assert_fails(
            "Group ubuntu (of the user to remove) has more than one entry in the image",
            [base(group=GROUP + "ubuntu:x:1002:\n")], **remove("ubuntu"))
        self.assert_fails("Invalid user name: a b", [base()], **remove("a b"))
        self.assert_fails(
            "Invalid remove_home of ubuntu: yes", [base()],
            remove_users=[dict(name="ubuntu", remove_home="yes")])

    def test_remove_group(self):
        _, files = self.edit(
            [base(group=GROUP + "legacy:x:0200:builder\n", gshadow=GSHADOW + "legacy:!::builder\n")],
            remove_groups=["legacy"])
        self.assertEqual(files["etc/group"], GROUP)
        self.assertEqual(files["etc/gshadow"], GSHADOW)

    def test_remove_group_fails(self):
        self.assert_fails("Group app (to remove) is not in the image", [base()], remove_groups=["app"])
        self.assert_fails(
            "Group builder can not be removed: it is the primary group of builder", [base()],
            remove_groups=["builder"])
        self.assert_fails(
            "Group builder can not be removed: it is the primary group of builder",
            [base(passwd=PASSWD.replace(":1001:1001:", ":1001:01001:"))],
            remove_groups=["builder"])
        self.assert_fails(
            "Group builder (to remove) has more than one entry in the image",
            [base(group=GROUP + "builder:x:1001:\n")],
            remove_groups=["builder"])

    def test_remove_reuse(self):
        # The names and ids of what is removed can be used by what is added.
        _, files = self.edit(
            [base(group=GROUP + "legacy:x:200:\n")],
            users=[dict(name="ubuntu", uid=1000, group=True, home="/home/app")],
            groups=[dict(name="legacy", gid=200)],
            remove_groups=["legacy"],
            **remove("ubuntu"))
        self.assertEqual(files["etc/passwd"].splitlines()[-1], "ubuntu:x:1000:1000::/home/app:/usr/sbin/nologin")
        self.assertEqual(files["etc/group"].splitlines()[-2:], ["legacy:x:200:", "ubuntu:x:1000:"])

    def test_remove_only_files_in_image(self):
        # With only removals, files are not added to an image that does not have them.
        names, _ = self.edit(
            [[e for e in base() if e[0] not in ["etc/shadow", "etc/gshadow"]]], **remove("ubuntu", home=False))
        self.assertEqual(names, ["etc/group", "etc/passwd"])

    def test_subids(self):
        subids = [("etc/subuid", "f", 0, "ubuntu:100000:65536\n"), ("etc/subgid", "f", 0, "builder:100000:65536\n")]
        # Only the file that a removal changes is in the layer.
        names, files = self.edit([base() + subids], **remove("ubuntu", home=False))
        self.assertEqual(names, ["etc/group", "etc/gshadow", "etc/passwd", "etc/shadow", "etc/subuid"])
        self.assertEqual(files["etc/subuid"], "")
        # Neither where users are only added, when they are not read.
        for subid in [("f", "ubuntu:100000:65536\n"), ("l", "/dev/null"), ("d", None)]:
            with self.subTest(subid=subid):
                names, _ = self.edit(
                    [base() + [("etc/subuid", subid[0], 0, subid[1])]],
                    users=[dict(name="app", gid=0, create_home=False)])
                self.assertEqual(names, ["etc/group", "etc/gshadow", "etc/passwd", "etc/shadow"])


if __name__ == "__main__":
    unittest.main()
