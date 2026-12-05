load("@rules_python//python:defs.bzl", "py_library")

# A Sphinx extension (`yaml_include`), with a directive (`yamlinclude`) to include a YAML file,
# or a node of it by its path. For the `deps` of `sphinx_html`, which must also have Sphinx
# and PyYAML.
py_library(
    name = "yaml_include",
    srcs = [
        "yaml_include/__init__.py",
        "yaml_include/directive.py",
        "yaml_include/resolve.py",
    ],
    imports = ["."],
    visibility = ["//visibility:public"],
)
