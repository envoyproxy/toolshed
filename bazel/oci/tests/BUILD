load("@rules_python//python:defs.bzl", "py_test")
load("//oci:defs.bzl", "oci_base_edit")
load(":tools.bzl", "toolchain_tool")

# A three layer image layout (with whiteouts, see `base_edit_test.py`), and package control archives.
filegroup(
    name = "layout",
    srcs = glob(["layout/**"]),
)

oci_base_edit(
    name = "base_edit",
    groups = [{
        "name": "proxy",
        "gid": 200,
    }],
    image = ":layout",
    packages = [
        "ca-certificates.control.tar.gz",
        "tzdata.control.tar.gz",
    ],
    users = [
        {
            # As `adduser --group --system envoy`.
            "name": "envoy",
            "group": True,
        },
        {
            "name": "worker",
            "create_home": False,
            "primary_group": "users",
        },
    ],
)

py_test(
    name = "base_edit_test",
    srcs = ["base_edit_test.py"],
    args = ["$(rootpath :base_edit)"],
    data = [":base_edit"],
)

# A two layer image layout with users to remove (see `base_edit_remove_test.py`): `ubuntu` (uid and
# gid 1000, as the default user of Ubuntu 24.04), with its own group, memberships, sub ids, home (which
# the second layer adds to) and mail spool, and `helper`, in the group `builder`.
filegroup(
    name = "layout_remove",
    srcs = glob(["layout_remove/**"]),
)

oci_base_edit(
    name = "base_edit_remove",
    image = ":layout_remove",
    remove_groups = ["legacy"],
    remove_users = [
        {
            # As `userdel --remove ubuntu`.
            "name": "ubuntu",
            "remove_home": True,
        },
        {
            # As `userdel helper`.
            "name": "helper",
        },
    ],
    users = [{
        # The ids of the removed user.
        "name": "app",
        "group": True,
        "uid": 1000,
    }],
)

py_test(
    name = "base_edit_remove_test",
    srcs = ["base_edit_remove_test.py"],
    args = ["$(rootpath :base_edit_remove)"],
    data = [":base_edit_remove"],
)

# The script, run on image layouts that the test creates, for what the rule can not test: the
# edits that fail the build, and layers that are not as tools write them.
[
    toolchain_tool(
        name = tool,
        tool = tool,
    )
    for tool in [
        "jq",
        "tar",
    ]
]

py_test(
    name = "base_edit_cases_test",
    srcs = ["base_edit_cases_test.py"],
    args = [
        "$(rootpath //oci/private:base_edit.sh)",
        "$(rootpath :jq)",
        "$(rootpath :tar)",
    ],
    data = [
        ":jq",
        ":tar",
        "//oci/private:base_edit.sh",
    ],
)
