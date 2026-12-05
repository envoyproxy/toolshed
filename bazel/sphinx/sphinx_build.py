"""`sphinx-build`, for `sphinx_build_binary`."""

import sys

from sphinx.cmd.build import main

if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
