"""Sphinx extension: `yamlinclude`, to include a YAML file, or a node of it by its path.

Add `yaml_include` to the `extensions` of `conf.py`. See `directive.py` for the directive, and
`resolve.py` for the paths.
"""


def setup(app):
    from yaml_include.directive import YAMLInclude

    # How many lines either side of a node to show, where the directive does not say. The node
    # is then emphasized, so that it stands out from the lines around it.
    app.add_config_value("yaml_include_context", 1, "env")
    # Whether to caption an include with a link to download the file, where the directive
    # has no caption of its own.
    app.add_config_value("yaml_include_caption", True, "env")
    # Whether to number the lines of an include, where the directive does not say.
    app.add_config_value("yaml_include_linenos", True, "env")
    app.add_directive("yamlinclude", YAMLInclude)
    return dict(parallel_read_safe=True, parallel_write_safe=True)
