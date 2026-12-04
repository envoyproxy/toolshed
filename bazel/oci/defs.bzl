"""Tools for building OCI images on a base image."""

load("//oci/private:base_edit.bzl", _base_edit = "base_edit")

def oci_base_edit(name, image, users = [], groups = [], packages = [], remove_users = [], remove_groups = [], **kwargs):
    """Edit the system files of a base image, as package and user management tools would.

    Reads `/etc/{passwd,group,shadow,gshadow,subuid,subgid}` and `/var/lib/dpkg/status` from the
    layers of `image`, and creates a layer (`<name>.tar`) with the users and groups removed and
    added, the home directories added (and whiteouts of those removed), and the packages added to
    the dpkg status. Nothing is run in the image.

    This is for adding to an existing base, eg the `RUN adduser ...` or `RUN apt-get install ...`
    steps of a Dockerfile, where tools that write the whole of these files (eg rules_distroless
    `passwd`, `group`, `dpkg_status`) would replace those of the base.

    Example, for `adduser --group --system envoy`, and packages installed with rules_distroless:

    ```starlark
    oci_base_edit(
        name = "base_edit",
        image = "@ubuntu_base",
        users = [{"name": "envoy", "group": True}],
        packages = [
            "@ubuntu_jammy//ca-certificates:control",
            "@ubuntu_jammy//tzdata:control",
        ],
    )

    oci_image(
        name = "image",
        base = "@ubuntu_base",
        tars = [
            ":base_edit",
            "@ubuntu_jammy//ca-certificates:data",
            "@ubuntu_jammy//tzdata:data",
            ...
        ],
    )
    ```

    Args:
        name: name of the target.
        image: the base image, an OCI image layout for a single platform (eg an `oci_pull` repo).
        users: users to add, dicts of:
            `name`;
            `uid` (default: the first free system id, from 100);
            `group`: `True` to add a group of the same name, with the same id if it is free
              (as `adduser --system --group`);
            `gid` or `primary_group` (default `nogroup`), if not `group`;
            `home` (default `/home/<name>`), `create_home` (default `True`),
            `home_mode` (default `0750`);
            `shell` (default `/usr/sbin/nologin`);
            `gecos`.
        groups: groups to add, dicts of `name`, and `gid` (default: the first free system id).
        packages: Debian package control archives, to add to the dpkg status as installed.
        remove_users: users of the image to remove (eg the `ubuntu` user of Ubuntu 24.04, which
            has uid `1000`), as `userdel` removes them, dicts of:
            `name`;
            `remove_home` (default `False`): `True` to also remove the home directory and mail
              spool (as `userdel --remove`), with whiteouts, where they are in the image.
            The user is removed from the groups and sub ids, with its group (of the same name) if
            that is not the primary group of another user, and has no other members. Users are
            removed before any are added, so their names and ids can be used again, but a home
            can not be created in a removed one.
            Where `userdel` would warn and carry on, the build fails: a home is only removed if
            it is a directory of the image layers (not one that is only implied by its contents,
            or through a symlink) that the user owns, and that is not, and does not contain, the
            home of another user, and a mail spool if it is a file that the user owns.
        remove_groups: names of groups of the image to remove (as `groupdel`), which must not be
            the primary group of a user.
        **kwargs: common attributes.
    """
    for user in remove_users:
        if type(user) != "dict" or not user.get("name"):
            fail("`remove_users` must be dicts with a `name`: %s" % (user,))
        unknown = [k for k in user if k not in ["name", "remove_home"]]
        if unknown:
            fail("Unknown keys of `remove_users` (%s): %s" % (user["name"], unknown))
        if type(user.get("remove_home", False)) != "bool":
            fail("`remove_home` of `remove_users` (%s) must be a bool" % user["name"])
    for group in remove_groups:
        if type(group) != "string":
            fail("`remove_groups` must be names: %s" % (group,))
    _base_edit(
        name = name,
        image = image,
        packages = packages,
        spec = json.encode({
            "groups": groups,
            "remove_groups": remove_groups,
            "remove_users": remove_users,
            "users": users,
        }),
        **kwargs
    )
