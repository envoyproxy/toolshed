"""Tests the layer created by `oci_base_edit` with removals (`:base_edit_remove`)."""

import sys
import tarfile
import unittest

LAYER = sys.argv.pop(1)


class BaseEditRemoveTest(unittest.TestCase):

    @classmethod
    def setUpClass(cls):
        with tarfile.open(LAYER) as tar:
            cls.members = {m.name.removeprefix("./"): m for m in tar.getmembers()}
            cls.files = {
                name: tar.extractfile(m).read().decode()
                for name, m in cls.members.items()
                if m.isfile()}

    def assert_member(self, name, mode, uid=0, gid=0, directory=False):
        member = self.members[name]
        self.assertEqual(member.isdir(), directory, name)
        self.assertEqual(oct(member.mode), oct(mode), name)
        self.assertEqual((member.uid, member.gid), (uid, gid), name)

    def test_contents(self):
        # The edited files (the sub id files too, as the removal changes them), the new home, and
        # whiteouts of the home and mail spool of `ubuntu`. The home of `helper` is kept, as it is
        # removed without `remove_home`.
        self.assertEqual(
            sorted(self.members),
            sorted([
                "etc/passwd", "etc/group", "etc/shadow", "etc/gshadow", "etc/subuid", "etc/subgid",
                "home/.wh.ubuntu", "home/app", "var/mail/.wh.ubuntu"
            ]))

    def test_passwd(self):
        # The removed users are gone, and the uid of `ubuntu` is used by the new user.
        self.assertEqual(
            self.files["etc/passwd"].splitlines(), [
                "root:x:0:0:root:/root:/bin/bash",
                "daemon:x:1:1:daemon:/usr/sbin:/usr/sbin/nologin",
                "mail:x:8:8:mail:/var/mail:/usr/sbin/nologin",
                "_apt:x:42:65534::/nonexistent:/usr/sbin/nologin",
                "nobody:x:65534:65534:nobody:/nonexistent:/usr/sbin/nologin",
                "builder:x:1001:1001::/home/builder:/bin/bash",
                "app:x:1000:1000::/home/app:/usr/sbin/nologin",
            ])
        self.assert_member("etc/passwd", 0o644)

    def test_group(self):
        # The removed users are no longer members. The group of `ubuntu` is removed with it (and
        # its id is used by the group of the new user), and `legacy` is removed as a group.
        self.assertEqual(
            self.files["etc/group"].splitlines(), [
                "root:x:0:",
                "daemon:x:1:",
                "adm:x:4:",
                "mail:x:8:",
                "sudo:x:27:builder",
                "shadow:x:42:",
                "users:x:100:",
                "builder:x:1001:",
                "nogroup:x:65534:",
                "app:x:1000:",
            ])
        self.assert_member("etc/group", 0o644)

    def test_shadow(self):
        self.assertEqual(
            self.files["etc/shadow"].splitlines(), [
                "root:*:20000:0:99999:7:::",
                "daemon:*:20000:0:99999:7:::",
                "mail:*:20000:0:99999:7:::",
                "_apt:*:20000:0:99999:7:::",
                "nobody:*:20000:0:99999:7:::",
                "builder:!:20000:0:99999:7:::",
                "app:*:20000:0:99999:7:::",
            ])
        # The removed users are no longer administrators or members.
        self.assertEqual(
            self.files["etc/gshadow"].splitlines(), [
                "root:*::",
                "daemon:*::",
                "adm:*::",
                "mail:*::",
                "sudo:*::builder",
                "shadow:*::",
                "users:*::",
                "builder:!::",
                "nogroup:*::",
                "app:!::",
            ])
        self.assert_member("etc/shadow", 0o640, gid=42)
        self.assert_member("etc/gshadow", 0o640, gid=42)

    def test_subids(self):
        # The sub ids of the removed user are removed, and the files keep their modes.
        self.assertEqual(self.files["etc/subuid"], "builder:165536:65536\n")
        self.assertEqual(self.files["etc/subgid"], "builder:265536:65536\n")
        self.assert_member("etc/subuid", 0o644)
        self.assert_member("etc/subgid", 0o600)

    def test_home(self):
        # Whiteouts (empty files) of the home and the mail spool, and the new home (`/home` is in
        # the image).
        for name in ["home/.wh.ubuntu", "var/mail/.wh.ubuntu"]:
            self.assertEqual(self.files[name], "")
            self.assert_member(name, 0o644)
        self.assert_member("home/app", 0o750, uid=1000, gid=1000, directory=True)


if __name__ == "__main__":
    unittest.main()
