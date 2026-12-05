yaml_include
============

The node, with a line either side of it, numbered as it is in the file, and captioned with a
link to the file:

.. yamlinclude:: config.yaml
   :name: route-config
   :path:
      static_resources.listeners[name=listener_0]
      filter_chains[0].filters
      [0]
      typed_config.route_config

How many lines are shown around a node can be changed, and this one has no caption:

.. yamlinclude:: config.yaml
   :name: admin-address
   :no-caption:
   :context: 2
   :path: admin.address.socket_address.address

Nodes of the node that is included can be emphasized, and this one is shown alone and is not
numbered:

.. yamlinclude:: config.yaml
   :name: http-filters
   :context: 0
   :no-linenos:
   :caption: The HTTP filters
   :path: static_resources.listeners[0].filter_chains[0].filters[0].typed_config.http_filters
   :emphasize:
      [name=envoy.filters.http.router]
      [0]
         typed_config

Without a path the file is included, and the options of ``literalinclude`` can be used:

.. yamlinclude:: config.yaml
   :name: lines
   :lines: 3-4

And ``literalinclude`` is as it is in Sphinx:

.. literalinclude:: config.yaml
   :language: yaml
   :name: plain
   :lines: 1-2
