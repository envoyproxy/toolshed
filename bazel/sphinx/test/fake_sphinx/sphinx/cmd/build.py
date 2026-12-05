"""Stands in for Sphinx in the tests, as `fake_sphinx_build.sh` does for `sphinx-build`.

Copies the source directory to the output directory, along with the arguments, the build config
and the environment it was given.
"""

import os
import pathlib
import shutil


def main(argv):
    *args, src_dir, out_dir = argv
    out = pathlib.Path(out_dir)
    cwd = f"{os.getcwd()}/"
    shutil.copytree(src_dir, out, dirs_exist_ok=True)
    # Everything but the source and output directories, which are absolute.
    out.joinpath("_args.txt").write_text(
        "".join(f"{arg.replace(cwd, '')}\n" for arg in args))
    config = pathlib.Path(os.environ["ENVOY_DOCS_BUILD_CONFIG"]).read_text()
    out.joinpath("_build.json").write_text(config.replace(cwd, ""))
    out.joinpath("_link_suffix.txt").write_text(
        f"{os.environ.get('ENVOY_DOCS_LINK_SUFFIX', 'UNSET')}\n")
    return 0
