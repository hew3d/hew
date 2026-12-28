<!--
GENERATED from crates/api registry — do not edit; regenerate with:
  REGENERATE_API_ARTIFACTS=1 cargo test -p api --test generate_artifacts
-->

# Hew API Reference

This is the mechanically published form of the command registry in
`crates/api/src/registry.rs` (docs/agents/HEW_API.md §9: "published from
it"). It is the per-command companion to HEW_API.md, which defines
the protocol every command obeys; this document lists what each one
actually is. One section per namespace, one entry per command, in
registry order.

New to the API? Read docs/API_GUIDE.md first — how to connect, what
a session looks like, and worked examples of the idioms these
entries assume (transactions, `$ref`, face locators, refusals).

## hew.array

### `hew.array.path`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Copy nodes along a sketch curve or face loop, with an optional scale ramp.

> **Preview.** Part of the preview feature Array along Path (`path-array`). Only a preview build serves it; a production build leaves it out of every listing and refuses it with `preview_only`.

**Params schema:**

```json
{
  "properties": {
    "align": {
      "description": "turn copies to follow the path tangent (default true)",
      "type": "boolean"
    },
    "count": {
      "description": "total instances including the original",
      "minimum": 2,
      "type": "integer"
    },
    "id": {
      "description": "The same as `nodes`; give one of the two, not both.",
      "type": "string"
    },
    "ids": {
      "description": "The same as `nodes`; give one of the two, not both.",
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "nodes": {
      "description": "ids of the objects, groups or instances to copy",
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "path": {
      "oneOf": [
        {
          "properties": {
            "curve": {
              "type": "string"
            }
          },
          "required": [
            "curve"
          ],
          "type": "object"
        },
        {
          "properties": {
            "face": {
              "description": "a face locator; its outer loop is a closed path",
              "type": "object"
            }
          },
          "required": [
            "face"
          ],
          "type": "object"
        },
        {
          "description": "Reserved: no kernel mapping yet, refuses unimplemented",
          "properties": {
            "edges": {
              "type": "array"
            }
          },
          "required": [
            "edges"
          ],
          "type": "object"
        }
      ]
    },
    "scale": {
      "description": "uniform scale at the first and last copy, linear between; default 1 to 1",
      "properties": {
        "from": {
          "type": "number"
        },
        "to": {
          "type": "number"
        }
      },
      "required": [
        "from",
        "to"
      ],
      "type": "object"
    }
  },
  "required": [
    "path",
    "count"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "node_ids": {
      "items": {
        "type": "string"
      },
      "type": "array"
    }
  },
  "required": [
    "node_ids"
  ],
  "type": "object"
}
```

**Refusals:**

- `amount_out_of_range` — That amount is out of range.
- `path_too_short_for_count` — The path is too short for that many copies.
- `array_count_too_large`
- `empty_path` — Follow Me needs a path. Send the line, curve, or face edges to follow, with at least two points on an open path or three on a closed one.
- `unknown_path_edge` — That path line is no longer there. The model changed since it was read. Query the model again and send a current edge.
- `path_branches` — The path forks — Follow Me needs one continuous run of lines. Select a single chain with no branches.
- `path_disconnected` — The path is in separate pieces. Select one connected run of lines.
- `path_segment_too_short` — Part of the path is too short to follow. Redraw the path without tiny segments.
- `empty_selection` — The selection has nothing visible to transform — everything in it is hidden or empty. Unhide its contents, or select something visible.
- `duplicate_member` — The same object is in the selection twice. Reselect and try again.
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_group` — That group is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_instance` — That component instance is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_face` — That face is no longer there. The model changed since it was read. Query the object's faces again and pick a current one.
- `unknown_entity`
- `locator_missed`
- `ambiguous_locator`
- `reflection`
- `unimplemented`
- `singular` — That transform would scale the object down to nothing, so it was refused.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

## hew.attr

### `hew.attr.delete`

- **Version:** 1
- **Tier:** Required
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** attributes.write

Delete one attribute key or a whole namespace.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "key": {
      "type": "string"
    },
    "ns": {
      "type": "string"
    },
    "target": {
      "oneOf": [
        {
          "description": "an entity's public id, or \"document\"",
          "type": "string"
        },
        {
          "additionalProperties": false,
          "properties": {
            "face": {
              "description": "a face locator: {object | path, at}, {object | path, ray}, or {\"$face\": \"label#key\"}; path is an occurrence path ending at the object, at and ray in the object's own frame: world coordinates for an object with no placement above it, the definition's coordinates for one reached through a placement"
            }
          },
          "required": [
            "face"
          ],
          "type": "object"
        },
        {
          "additionalProperties": false,
          "properties": {
            "edge": {
              "description": "a solid edge locator: {object | path, at}, at in the object's own frame: world coordinates for an object with no placement above it, the definition's coordinates for one reached through a placement"
            }
          },
          "required": [
            "edge"
          ],
          "type": "object"
        }
      ]
    }
  },
  "required": [
    "target",
    "ns"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `unknown_face` — That face is no longer there. The model changed since it was read. Query the object's faces again and pick a current one.
- `unknown_edge` — That edge is no longer there. The model changed since it was read. Query the model again and pick a current one.
- `not_a_solid_edge`
- `locator_missed`
- `ambiguous_locator`
- `face_token_unknown`
- `face_token_stale`
- `unknown_occurrence`
- `not_an_object`
- `explode_session_scope` — That isn't available while a group or component is open for editing. Exit it first, then try again.
- `invalid_attr_name` — Attribute names need both a namespace and a key. Give the attribute a non-empty name and try again.
- `reserved_attr_namespace`
- `attr_namespace_not_granted`
- `unknown_attr` — That attribute doesn't exist on this item, so there was nothing to remove.
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_group` — That group is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_instance` — That component instance is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_sketch` — That sketch is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_guide` — That guide is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_material` — That material is no longer in the palette. Pick another swatch.
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_tag` — That tag doesn't exist in this model. Check the tag name and try again.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.attr.get`

- **Version:** 1
- **Tier:** Required
- **Class:** read-only
- **Served:** kernel
- **Permission:** model.read

Read a target's attribute dictionaries.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "ns": {
      "type": "string"
    },
    "target": {
      "oneOf": [
        {
          "description": "an entity's public id, or \"document\"",
          "type": "string"
        },
        {
          "additionalProperties": false,
          "properties": {
            "face": {
              "description": "a face locator: {object | path, at}, {object | path, ray}, or {\"$face\": \"label#key\"}; path is an occurrence path ending at the object, at and ray in the object's own frame: world coordinates for an object with no placement above it, the definition's coordinates for one reached through a placement"
            }
          },
          "required": [
            "face"
          ],
          "type": "object"
        },
        {
          "additionalProperties": false,
          "properties": {
            "edge": {
              "description": "a solid edge locator: {object | path, at}, at in the object's own frame: world coordinates for an object with no placement above it, the definition's coordinates for one reached through a placement"
            }
          },
          "required": [
            "edge"
          ],
          "type": "object"
        }
      ]
    }
  },
  "required": [
    "target"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `unknown_face` — That face is no longer there. The model changed since it was read. Query the object's faces again and pick a current one.
- `unknown_edge` — That edge is no longer there. The model changed since it was read. Query the model again and pick a current one.
- `not_a_solid_edge`
- `locator_missed`
- `ambiguous_locator`
- `face_token_unknown`
- `face_token_stale`
- `unknown_occurrence`
- `not_an_object`
- `explode_session_scope` — That isn't available while a group or component is open for editing. Exit it first, then try again.
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_group` — That group is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_instance` — That component instance is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_sketch` — That sketch is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_guide` — That guide is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_material` — That material is no longer in the palette. Pick another swatch.
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_tag` — That tag doesn't exist in this model. Check the tag name and try again.

### `hew.attr.set`

- **Version:** 1
- **Tier:** Required
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** attributes.write

Write one attribute key.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "key": {
      "type": "string"
    },
    "ns": {
      "type": "string"
    },
    "target": {
      "oneOf": [
        {
          "description": "an entity's public id, or \"document\"",
          "type": "string"
        },
        {
          "additionalProperties": false,
          "properties": {
            "face": {
              "description": "a face locator: {object | path, at}, {object | path, ray}, or {\"$face\": \"label#key\"}; path is an occurrence path ending at the object, at and ray in the object's own frame: world coordinates for an object with no placement above it, the definition's coordinates for one reached through a placement"
            }
          },
          "required": [
            "face"
          ],
          "type": "object"
        },
        {
          "additionalProperties": false,
          "properties": {
            "edge": {
              "description": "a solid edge locator: {object | path, at}, at in the object's own frame: world coordinates for an object with no placement above it, the definition's coordinates for one reached through a placement"
            }
          },
          "required": [
            "edge"
          ],
          "type": "object"
        }
      ]
    },
    "value": {
      "description": "any JSON, stored as sent; replaced only when the whole value is a $ref to an earlier command of the transaction"
    }
  },
  "required": [
    "target",
    "ns",
    "key",
    "value"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `unknown_face` — That face is no longer there. The model changed since it was read. Query the object's faces again and pick a current one.
- `unknown_edge` — That edge is no longer there. The model changed since it was read. Query the model again and pick a current one.
- `not_a_solid_edge`
- `locator_missed`
- `ambiguous_locator`
- `face_token_unknown`
- `face_token_stale`
- `unknown_occurrence`
- `not_an_object`
- `explode_session_scope` — That isn't available while a group or component is open for editing. Exit it first, then try again.
- `invalid_attr_name` — Attribute names need both a namespace and a key. Give the attribute a non-empty name and try again.
- `reserved_attr_namespace`
- `attr_namespace_not_granted`
- `non_finite_attr_value` — Attribute numbers can't be NaN or infinity. Use a finite number and try again.
- `attr_value_too_deep` — This attribute value is nested too deeply to store. Flatten it and try again.
- `unrepresentable_attr_value`
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_group` — That group is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_instance` — That component instance is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_sketch` — That sketch is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_guide` — That guide is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_material` — That material is no longer in the palette. Pick another swatch.
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_tag` — That tag doesn't exist in this model. Check the tag name and try again.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

## hew.clipboard

### `hew.clipboard.read_text`

- **Version:** 1
- **Tier:** Standard
- **Class:** solitary
- **Served:** host
- **Permission:** clipboard

Read the clipboard's text, at most 1 MiB. Only right after the person acted in this plugin's menu item, button or window. Any caller but a running plugin is refused host_capability_missing.

> **Preview.** Part of the preview feature Plugins (`plugins`). Only a preview build serves it; a production build leaves it out of every listing and refuses it with `preview_only`.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "required": [],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "text": {
      "type": "string"
    }
  },
  "required": [
    "text"
  ],
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`
- `no_user_activation`
- `clipboard_too_large`
- `clipboard_unavailable`
- `dry_run_host_command`

### `hew.clipboard.write_text`

- **Version:** 1
- **Tier:** Standard
- **Class:** solitary
- **Served:** host
- **Permission:** clipboard

Replace the clipboard's text, at most 1 MiB. The text travels beside the call, never in its params, so use the SDK's hew.clipboard.writeText(text). Any caller but a running plugin is refused host_capability_missing.

> **Preview.** Part of the preview feature Plugins (`plugins`). Only a preview build serves it; a production build leaves it out of every listing and refuses it with `preview_only`.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "required": [],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "required": [],
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`
- `clipboard_too_large`
- `clipboard_unavailable`
- `files_quota_exceeded`
- `dry_run_host_command`

## hew.component

### `hew.component.create`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Fold a selection into a definition plus one instance, or into the definition alone with place false.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "members": {
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "place": {
      "default": true,
      "type": "boolean"
    }
  },
  "required": [
    "members"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "component": {
      "type": "string"
    },
    "instance": {
      "type": "string"
    }
  },
  "required": [
    "component"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `empty_component` — Select at least one object to turn into a component.
- `duplicate_member` — The same object is in the selection twice. Reselect and try again.
- `nested_component_unsupported`
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_group` — That group is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_instance` — That component instance is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.component.explode`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Bake an instance into world geometry.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "id": {
      "description": "The same as `instance`; give one of the two, not both.",
      "type": "string"
    },
    "instance": {
      "type": "string"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "objects": {
      "items": {
        "type": "string"
      },
      "type": "array"
    }
  },
  "required": [
    "objects"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `unknown_instance` — That component instance is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `cannot_explode_reflected`
- `face_not_flat` — That shape is too far from the origin, or would be stretched too far, for its faces to stay flat, so it was refused. Try moving it closer to the origin, or use a smaller change.
- `singular` — That transform would scale the object down to nothing, so it was refused.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.component.flip_instance`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Mirror one world instance across one of its definition's local axes.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "axis": {
      "description": "the definition-local axis to mirror across (the plane normal to it, through the local origin)",
      "enum": [
        "x",
        "y",
        "z"
      ],
      "type": "string"
    },
    "id": {
      "description": "The same as `instance`; give one of the two, not both.",
      "type": "string"
    },
    "instance": {
      "description": "a world instance (\"ins_…\")",
      "type": "string"
    }
  },
  "required": [
    "axis"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "instance": {
      "type": "string"
    },
    "mirrored": {
      "description": "whether the new pose's determinant is negative",
      "type": "boolean"
    },
    "pose": {
      "description": "the new pose, row-major 3×4",
      "items": {
        "type": "number"
      },
      "maxItems": 12,
      "minItems": 12,
      "type": "array"
    }
  },
  "required": [
    "instance",
    "pose",
    "mirrored"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `face_not_flat` — That shape is too far from the origin, or would be stretched too far, for its faces to stay flat, so it was refused. Try moving it closer to the origin, or use a smaller change.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.component.import_definition`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** host
- **Permission:** model.write

Turn a file (hew, skp, glb, gltf, stl, dae), given as bytes or by path, into one unplaced component definition, reusing the definition an earlier import of the same bytes made. Place it with hew.component.place.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "bytes_base64": {
      "description": "the file's bytes; give exactly one of bytes_base64 and path. One request's definition imports take at most 64 MiB of files and images together",
      "type": "string"
    },
    "format": {
      "description": "the file's format; a picture format is refused",
      "enum": [
        "hew",
        "skp",
        "glb",
        "gltf",
        "stl",
        "dae"
      ],
      "type": "string"
    },
    "images": {
      "additionalProperties": {
        "type": "object"
      },
      "description": "COLLADA texture images by the uri the file uses: {bytes_base64, format: png|jpeg}; only with bytes_base64",
      "type": "object"
    },
    "name": {
      "description": "the definition's name when this import creates it (a later import of the same bytes keeps the first name); at most 128 bytes, no control characters; default \"Imported\"",
      "type": "string"
    },
    "path": {
      "description": "the file to read, in place of bytes_base64; the pictures beside a .dae are read with it, and it counts toward the same 64 MiB",
      "type": "string"
    },
    "units": {
      "description": "meters-per-source-unit hint; STL requires it, other formats ignore it",
      "enum": [
        "m",
        "mm",
        "cm",
        "in"
      ],
      "type": "string"
    }
  },
  "required": [
    "format"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "definition": {
      "description": "the definition's cmp_ id, ready for hew.component.place",
      "type": "string"
    },
    "report": {
      "properties": {
        "members": {
          "description": "all direct members: objects, groups, and nested instances",
          "type": "integer"
        },
        "objects": {
          "description": "the definition's direct member objects",
          "type": "integer"
        }
      },
      "required": [
        "objects",
        "members"
      ],
      "type": "object"
    },
    "reused": {
      "description": "true when an earlier import of the same bytes already made it; nothing changed",
      "type": "boolean"
    }
  },
  "required": [
    "definition",
    "reused",
    "report"
  ],
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`
- `units_required`
- `load_failed` — The Library item couldn't be read, so the part wasn't updated. The Library file may be damaged.
- `unsupported_format`
- `unsupported_for_definition`
- `import_too_large`
- `empty_group` — Select at least one object to group.
- `explode_session_scope` — That isn't available while a group or component is open for editing. Exit it first, then try again.
- `component_expansion_exceeded` — That would multiply past a million rendered component parts. Reduce how many copies the nested components repeat — explode or thin out a level — and try again.

### `hew.component.make_unique`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Give one placement its own private definition (through an occurrence path at any depth), with the old-to-new id map.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "cascade": {
      "default": true,
      "description": "true: every instance on the path is made unique in turn, so only the placement at the end diverges; false: only the last definition is forked, in place inside its owner, so every placement of the owners changes",
      "type": "boolean"
    },
    "deep": {
      "default": false,
      "description": "also give every nested definition of the fork a private copy",
      "type": "boolean"
    },
    "id": {
      "description": "The same as `instance`; give one of the two, not both.",
      "type": "string"
    },
    "instance": {
      "description": "a world placement: the same as path [instance]",
      "type": "string"
    },
    "path": {
      "description": "instance ids, outermost first; the last is the placement to fork",
      "items": {
        "type": "string"
      },
      "minItems": 1,
      "type": "array"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "component": {
      "description": "the forked definition",
      "type": "string"
    },
    "instance": {
      "description": "the placement at the end of the path after the call: the leaf itself for a one-element path, its divergent twin (a value in remap) for a deeper one",
      "type": "string"
    },
    "remap": {
      "additionalProperties": {
        "type": "string"
      },
      "description": "every id the call minted, keyed by the id it copies, over every kind (objects, groups, instances, definitions); only new ids are values",
      "type": "object"
    }
  },
  "required": [
    "component",
    "instance",
    "remap"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `unknown_occurrence`
- `unknown_instance` — That component instance is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `explode_session_scope` — That isn't available while a group or component is open for editing. Exit it first, then try again.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.component.place`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Place an instance of a definition at a pose.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "component": {
      "type": "string"
    },
    "pose": {
      "description": "{\"translation\": [x, y, z]} and no other key, or 12 row-major affine numbers to rotate or scale too; default the identity"
    }
  },
  "required": [
    "component"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "instance": {
      "type": "string"
    }
  },
  "required": [
    "instance"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `singular` — That transform would scale the object down to nothing, so it was refused.
- `face_not_flat` — That shape is too far from the origin, or would be stretched too far, for its faces to stay flat, so it was refused. Try moving it closer to the origin, or use a smaller change.

### `hew.component.promote`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Make a set of linked copies a named component: removes its linked mark and names its definition.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "component": {
      "description": "the linked set's definition (cmp_)",
      "type": "string"
    },
    "name": {
      "description": "the component's name: not blank, at most 128 bytes, no control characters",
      "type": "string"
    }
  },
  "required": [
    "component",
    "name"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "component": {
      "type": "string"
    }
  },
  "required": [
    "component"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `not_linked` — This is already a component, not a set of linked copies, so there's nothing to change.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.component.rebase`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Re-express a definition in a new frame; every placement is compensated, so nothing moves on screen.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "id": {
      "description": "a definition (\"cmp_…\"), or an instance (\"ins_…\") meaning its definition",
      "type": "string"
    },
    "origin": {
      "description": "the new origin, in the definition's current local coordinates",
      "items": {
        "type": "number"
      },
      "maxItems": 3,
      "minItems": 3,
      "type": "array"
    },
    "x": {
      "description": "the new x axis, unit length, in the definition's current local coordinates",
      "items": {
        "type": "number"
      },
      "maxItems": 3,
      "minItems": 3,
      "type": "array"
    },
    "y": {
      "description": "the new y axis, unit length and perpendicular to x; z is x × y",
      "items": {
        "type": "number"
      },
      "maxItems": 3,
      "minItems": 3,
      "type": "array"
    }
  },
  "required": [
    "id",
    "origin",
    "x",
    "y"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "component": {
      "type": "string"
    },
    "instances_updated": {
      "description": "how many instances place the definition, world or nested in another definition; each pose was compensated",
      "minimum": 0,
      "type": "integer"
    }
  },
  "required": [
    "component",
    "instances_updated"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `invalid_frame` — That frame is not a valid right-handed set of axes. Give three unit-length, mutually perpendicular directions.
- `rebase_during_session` — Finish editing the component before changing its axes.
- `face_not_flat` — That shape is too far from the origin, or would be stretched too far, for its faces to stay flat, so it was refused. Try moving it closer to the origin, or use a smaller change.
- `singular` — That transform would scale the object down to nothing, so it was refused.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

## hew.compute

### `hew.compute.boolean`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** kernel
- **Permission:** model.read

Union, subtract, or intersect two solids without touching the document; answers the result's measure, mesh, topology, or shell count.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "a": {
      "description": "SolidSpec: {id|path, pose?} (exactly one object), {prism: {plane, loops, distance}} (first loop outer, the rest holes), or {box: {min, max, pose?}}",
      "oneOf": [
        {
          "additionalProperties": false,
          "properties": {
            "id": {
              "type": "string"
            },
            "pose": {
              "description": "row-major 3×4; replaces the world pose; a mirroring pose refuses mirrored_pose",
              "items": {
                "type": "number"
              },
              "maxItems": 12,
              "minItems": 12,
              "type": "array"
            }
          },
          "required": [
            "id"
          ],
          "type": "object"
        },
        {
          "additionalProperties": false,
          "properties": {
            "path": {
              "items": {
                "type": "string"
              },
              "minItems": 1,
              "type": "array"
            },
            "pose": {
              "description": "row-major 3×4; replaces the world pose; a mirroring pose refuses mirrored_pose",
              "items": {
                "type": "number"
              },
              "maxItems": 12,
              "minItems": 12,
              "type": "array"
            }
          },
          "required": [
            "path"
          ],
          "type": "object"
        },
        {
          "additionalProperties": false,
          "properties": {
            "prism": {
              "additionalProperties": false,
              "properties": {
                "distance": {
                  "type": "number"
                },
                "loops": {
                  "items": {
                    "items": {
                      "items": {
                        "type": "number"
                      },
                      "maxItems": 3,
                      "minItems": 3,
                      "type": "array"
                    },
                    "minItems": 3,
                    "type": "array"
                  },
                  "minItems": 1,
                  "type": "array"
                },
                "plane": {
                  "additionalProperties": false,
                  "description": "world coordinates",
                  "properties": {
                    "normal": {
                      "items": {
                        "type": "number"
                      },
                      "maxItems": 3,
                      "minItems": 3,
                      "type": "array"
                    },
                    "origin": {
                      "items": {
                        "type": "number"
                      },
                      "maxItems": 3,
                      "minItems": 3,
                      "type": "array"
                    }
                  },
                  "required": [
                    "origin",
                    "normal"
                  ],
                  "type": "object"
                }
              },
              "required": [
                "plane",
                "loops",
                "distance"
              ],
              "type": "object"
            }
          },
          "required": [
            "prism"
          ],
          "type": "object"
        },
        {
          "additionalProperties": false,
          "properties": {
            "box": {
              "additionalProperties": false,
              "properties": {
                "max": {
                  "items": {
                    "type": "number"
                  },
                  "maxItems": 3,
                  "minItems": 3,
                  "type": "array"
                },
                "min": {
                  "items": {
                    "type": "number"
                  },
                  "maxItems": 3,
                  "minItems": 3,
                  "type": "array"
                },
                "pose": {
                  "description": "row-major 3×4; replaces the world pose; a mirroring pose refuses mirrored_pose",
                  "items": {
                    "type": "number"
                  },
                  "maxItems": 12,
                  "minItems": 12,
                  "type": "array"
                }
              },
              "required": [
                "min",
                "max"
              ],
              "type": "object"
            }
          },
          "required": [
            "box"
          ],
          "type": "object"
        }
      ]
    },
    "b": {
      "description": "SolidSpec: {id|path, pose?} (exactly one object), {prism: {plane, loops, distance}} (first loop outer, the rest holes), or {box: {min, max, pose?}}",
      "oneOf": [
        {
          "additionalProperties": false,
          "properties": {
            "id": {
              "type": "string"
            },
            "pose": {
              "description": "row-major 3×4; replaces the world pose; a mirroring pose refuses mirrored_pose",
              "items": {
                "type": "number"
              },
              "maxItems": 12,
              "minItems": 12,
              "type": "array"
            }
          },
          "required": [
            "id"
          ],
          "type": "object"
        },
        {
          "additionalProperties": false,
          "properties": {
            "path": {
              "items": {
                "type": "string"
              },
              "minItems": 1,
              "type": "array"
            },
            "pose": {
              "description": "row-major 3×4; replaces the world pose; a mirroring pose refuses mirrored_pose",
              "items": {
                "type": "number"
              },
              "maxItems": 12,
              "minItems": 12,
              "type": "array"
            }
          },
          "required": [
            "path"
          ],
          "type": "object"
        },
        {
          "additionalProperties": false,
          "properties": {
            "prism": {
              "additionalProperties": false,
              "properties": {
                "distance": {
                  "type": "number"
                },
                "loops": {
                  "items": {
                    "items": {
                      "items": {
                        "type": "number"
                      },
                      "maxItems": 3,
                      "minItems": 3,
                      "type": "array"
                    },
                    "minItems": 3,
                    "type": "array"
                  },
                  "minItems": 1,
                  "type": "array"
                },
                "plane": {
                  "additionalProperties": false,
                  "description": "world coordinates",
                  "properties": {
                    "normal": {
                      "items": {
                        "type": "number"
                      },
                      "maxItems": 3,
                      "minItems": 3,
                      "type": "array"
                    },
                    "origin": {
                      "items": {
                        "type": "number"
                      },
                      "maxItems": 3,
                      "minItems": 3,
                      "type": "array"
                    }
                  },
                  "required": [
                    "origin",
                    "normal"
                  ],
                  "type": "object"
                }
              },
              "required": [
                "plane",
                "loops",
                "distance"
              ],
              "type": "object"
            }
          },
          "required": [
            "prism"
          ],
          "type": "object"
        },
        {
          "additionalProperties": false,
          "properties": {
            "box": {
              "additionalProperties": false,
              "properties": {
                "max": {
                  "items": {
                    "type": "number"
                  },
                  "maxItems": 3,
                  "minItems": 3,
                  "type": "array"
                },
                "min": {
                  "items": {
                    "type": "number"
                  },
                  "maxItems": 3,
                  "minItems": 3,
                  "type": "array"
                },
                "pose": {
                  "description": "row-major 3×4; replaces the world pose; a mirroring pose refuses mirrored_pose",
                  "items": {
                    "type": "number"
                  },
                  "maxItems": 12,
                  "minItems": 12,
                  "type": "array"
                }
              },
              "required": [
                "min",
                "max"
              ],
              "type": "object"
            }
          },
          "required": [
            "box"
          ],
          "type": "object"
        }
      ]
    },
    "op": {
      "enum": [
        "union",
        "subtract",
        "intersect"
      ],
      "type": "string"
    },
    "want": {
      "description": "the result blocks to answer; defaults to [\"measure\"]",
      "items": {
        "enum": [
          "mesh",
          "topology",
          "measure",
          "shells"
        ],
        "type": "string"
      },
      "type": "array"
    }
  },
  "required": [
    "op",
    "a",
    "b"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "measure": {
      "properties": {
        "area": {
          "description": "square meters, holes subtracted",
          "type": "number"
        },
        "bbox": {
          "properties": {
            "max": {
              "items": {
                "type": "number"
              },
              "maxItems": 3,
              "minItems": 3,
              "type": "array"
            },
            "min": {
              "items": {
                "type": "number"
              },
              "maxItems": 3,
              "minItems": 3,
              "type": "array"
            }
          },
          "required": [
            "min",
            "max"
          ],
          "type": [
            "object",
            "null"
          ]
        },
        "volume": {
          "description": "cubic meters; null for an object that is not watertight",
          "type": [
            "number",
            "null"
          ]
        }
      },
      "required": [
        "volume",
        "area",
        "bbox"
      ],
      "type": "object"
    },
    "mesh": {
      "additionalProperties": false,
      "properties": {
        "face_indices_base64": {
          "description": "u32 little-endian per triangle: the face's index in hew.query.topology's faces, plus its part's face_index_base",
          "type": "string"
        },
        "indices_base64": {
          "description": "u32 little-endian, three per triangle, counter-clockwise from outside",
          "type": "string"
        },
        "normals_base64": {
          "description": "f32 little-endian xyz per vertex, unit length",
          "type": "string"
        },
        "parts": {
          "items": {
            "additionalProperties": false,
            "properties": {
              "face_index_base": {
                "minimum": 0,
                "type": "integer"
              },
              "id": {
                "description": "null on a computed mesh",
                "type": [
                  "string",
                  "null"
                ]
              },
              "index_base": {
                "minimum": 0,
                "type": "integer"
              },
              "index_count": {
                "minimum": 0,
                "type": "integer"
              }
            },
            "required": [
              "id",
              "face_index_base",
              "index_base",
              "index_count"
            ],
            "type": "object"
          },
          "type": "array"
        },
        "positions_base64": {
          "description": "f32 little-endian xyz per vertex",
          "type": "string"
        },
        "triangle_count": {
          "minimum": 0,
          "type": "integer"
        },
        "vertex_count": {
          "minimum": 0,
          "type": "integer"
        }
      },
      "required": [
        "vertex_count",
        "triangle_count",
        "positions_base64",
        "normals_base64",
        "indices_base64",
        "face_indices_base64",
        "parts"
      ],
      "type": "object"
    },
    "shells": {
      "description": "connected pieces in the result",
      "minimum": 0,
      "type": "integer"
    },
    "solid": {
      "description": "false when nothing is left (no other block then)",
      "type": "boolean"
    },
    "tidied": {
      "description": "present only when the boolean's cut left faces narrower than feature_min (0.1 µm): it merged them into their neighbors, moving no point farther than twice feature_min, or kept them when merging could not give a valid solid. Several booleans in one command sum",
      "properties": {
        "faces_split": {
          "description": "faces split into flat triangles because a moved point bent them",
          "minimum": 0,
          "type": "integer"
        },
        "feature_min": {
          "description": "meters: 1e-7",
          "type": "number"
        },
        "max_move": {
          "description": "meters, at most twice feature_min",
          "minimum": 0,
          "type": "number"
        },
        "points_moved": {
          "minimum": 0,
          "type": "integer"
        },
        "sites": {
          "description": "one point per place something was merged, the first 16: world coordinates, except where the boolean ran in a definition's own geometry (a push_pull on a definition member, a rejoin of a definition's pieces), which reports the definition's coordinates",
          "items": {
            "items": {
              "type": "number"
            },
            "maxItems": 3,
            "minItems": 3,
            "type": "array"
          },
          "maxItems": 16,
          "type": "array"
        },
        "sites_total": {
          "minimum": 0,
          "type": "integer"
        },
        "slivers_kept": {
          "description": "faces under feature_min the result still holds",
          "minimum": 0,
          "type": "integer"
        },
        "slivers_merged": {
          "description": "faces under feature_min the merge removed",
          "minimum": 0,
          "type": "integer"
        }
      },
      "required": [
        "slivers_merged",
        "slivers_kept",
        "points_moved",
        "max_move",
        "faces_split",
        "sites",
        "sites_total",
        "feature_min"
      ],
      "type": "object"
    },
    "topology": {
      "additionalProperties": false,
      "properties": {
        "edges": {
          "items": {
            "description": "{index, a, b (vertex indices), faces: [face indices, 1 or 2], curve: {kind: \"circle\", center, axis, radius} | null, attrs: the edge's attribute dictionary, {} for none}",
            "type": "object"
          },
          "type": "array"
        },
        "faces": {
          "items": {
            "description": "{index, plane: {point, normal}, outer: [vertex indices], holes: [[...]], material, back_material, surface: {kind: \"cylinder\", axis_point, axis, radius} | null, area, attrs: the face's attribute dictionary, {} for none}",
            "type": "object"
          },
          "type": "array"
        },
        "object": {
          "description": "null on a computed solid",
          "type": [
            "string",
            "null"
          ]
        },
        "vertices": {
          "items": {
            "items": {
              "type": "number"
            },
            "maxItems": 3,
            "minItems": 3,
            "type": "array"
          },
          "type": "array"
        }
      },
      "required": [
        "object",
        "vertices",
        "faces",
        "edges"
      ],
      "type": "object"
    }
  },
  "required": [
    "solid"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `unknown_occurrence`
- `not_an_object`
- `mirrored_pose`
- `compute_busy`
- `compute_too_large`
- `mesh_too_large`
- `face_not_flat` — That shape is too far from the origin, or would be stretched too far, for its faces to stay flat, so it was refused. Try moving it closer to the origin, or use a smaller change.
- `operand_not_solid` — Combining needs a solid on both sides. To make it solid, select it and choose Object ▸ Make Solid…
- `degenerate_contact` — The objects only touch, or graze each other along an edge or at a corner, so there is no clean solid to make. Nudge one object a little and try again.
- `operand_face_not_flat` — One of these objects has a face that isn't flat enough to cut. Some imported models have them. Try the cut on a different part of the object, or export the model again from the program it came from with its faces as triangles.
- `arrangement_failed` — Hew couldn't work out a clean result where these two objects meet. Move one of them a little and try again. If it keeps happening, please send a bug report with Help ▸ Report Bug.
- `result_too_thin` — The cut passes so close to a corner or edge that it would leave a piece too thin to keep. Move one of the objects a tiny bit (a hundredth of a millimeter is enough) and try again.
- `nothing_removed` — Nothing was cut away: the solids only touch or sit apart. Check that each cutter is the shape you expect, then move it so it passes through the solid you're cutting.
- `singular_transform` — One object's placement is scaled down to nothing, so the operation can't run.

### `hew.compute.measure`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** kernel
- **Permission:** model.read

Volume, surface area, bounding box, and centroid of a solid.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "solid": {
      "description": "SolidSpec: {id|path, pose?} (exactly one object), {prism: {plane, loops, distance}} (first loop outer, the rest holes), or {box: {min, max, pose?}}",
      "oneOf": [
        {
          "additionalProperties": false,
          "properties": {
            "id": {
              "type": "string"
            },
            "pose": {
              "description": "row-major 3×4; replaces the world pose; a mirroring pose refuses mirrored_pose",
              "items": {
                "type": "number"
              },
              "maxItems": 12,
              "minItems": 12,
              "type": "array"
            }
          },
          "required": [
            "id"
          ],
          "type": "object"
        },
        {
          "additionalProperties": false,
          "properties": {
            "path": {
              "items": {
                "type": "string"
              },
              "minItems": 1,
              "type": "array"
            },
            "pose": {
              "description": "row-major 3×4; replaces the world pose; a mirroring pose refuses mirrored_pose",
              "items": {
                "type": "number"
              },
              "maxItems": 12,
              "minItems": 12,
              "type": "array"
            }
          },
          "required": [
            "path"
          ],
          "type": "object"
        },
        {
          "additionalProperties": false,
          "properties": {
            "prism": {
              "additionalProperties": false,
              "properties": {
                "distance": {
                  "type": "number"
                },
                "loops": {
                  "items": {
                    "items": {
                      "items": {
                        "type": "number"
                      },
                      "maxItems": 3,
                      "minItems": 3,
                      "type": "array"
                    },
                    "minItems": 3,
                    "type": "array"
                  },
                  "minItems": 1,
                  "type": "array"
                },
                "plane": {
                  "additionalProperties": false,
                  "description": "world coordinates",
                  "properties": {
                    "normal": {
                      "items": {
                        "type": "number"
                      },
                      "maxItems": 3,
                      "minItems": 3,
                      "type": "array"
                    },
                    "origin": {
                      "items": {
                        "type": "number"
                      },
                      "maxItems": 3,
                      "minItems": 3,
                      "type": "array"
                    }
                  },
                  "required": [
                    "origin",
                    "normal"
                  ],
                  "type": "object"
                }
              },
              "required": [
                "plane",
                "loops",
                "distance"
              ],
              "type": "object"
            }
          },
          "required": [
            "prism"
          ],
          "type": "object"
        },
        {
          "additionalProperties": false,
          "properties": {
            "box": {
              "additionalProperties": false,
              "properties": {
                "max": {
                  "items": {
                    "type": "number"
                  },
                  "maxItems": 3,
                  "minItems": 3,
                  "type": "array"
                },
                "min": {
                  "items": {
                    "type": "number"
                  },
                  "maxItems": 3,
                  "minItems": 3,
                  "type": "array"
                },
                "pose": {
                  "description": "row-major 3×4; replaces the world pose; a mirroring pose refuses mirrored_pose",
                  "items": {
                    "type": "number"
                  },
                  "maxItems": 12,
                  "minItems": 12,
                  "type": "array"
                }
              },
              "required": [
                "min",
                "max"
              ],
              "type": "object"
            }
          },
          "required": [
            "box"
          ],
          "type": "object"
        }
      ]
    }
  },
  "required": [
    "solid"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "area": {
      "description": "square meters, holes subtracted",
      "type": "number"
    },
    "bbox": {
      "properties": {
        "max": {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        },
        "min": {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        }
      },
      "required": [
        "min",
        "max"
      ],
      "type": [
        "object",
        "null"
      ]
    },
    "centroid": {
      "description": "the volume centroid; null for an object that is not watertight",
      "items": {
        "type": "number"
      },
      "maxItems": 3,
      "minItems": 3,
      "type": [
        "array",
        "null"
      ]
    },
    "volume": {
      "description": "cubic meters; null for an object that is not watertight",
      "type": [
        "number",
        "null"
      ]
    }
  },
  "required": [
    "volume",
    "area",
    "bbox",
    "centroid"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `unknown_occurrence`
- `not_an_object`
- `mirrored_pose`
- `compute_busy`
- `compute_too_large`
- `face_not_flat` — That shape is too far from the origin, or would be stretched too far, for its faces to stay flat, so it was refused. Try moving it closer to the origin, or use a smaller change.

### `hew.compute.offset`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** kernel
- **Permission:** model.read

Offset closed 2D loops outward or inward by a distance.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "distance": {
      "description": "positive grows the material, negative shrinks it",
      "type": "number"
    },
    "join": {
      "description": "miter (the default); round is reserved and not available yet",
      "enum": [
        "miter",
        "round"
      ],
      "type": "string"
    },
    "loops": {
      "description": "closed 2D loops, the first the outer boundary, the rest holes, in either winding",
      "items": {
        "items": {
          "items": {
            "type": "number"
          },
          "maxItems": 2,
          "minItems": 2,
          "type": "array"
        },
        "minItems": 3,
        "type": "array"
      },
      "minItems": 1,
      "type": "array"
    }
  },
  "required": [
    "loops",
    "distance"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "loops": {
      "items": {
        "properties": {
          "edges": {
            "items": {
              "oneOf": [
                {
                  "properties": {
                    "a": {
                      "items": {
                        "type": "number"
                      },
                      "maxItems": 2,
                      "minItems": 2,
                      "type": "array"
                    },
                    "b": {
                      "items": {
                        "type": "number"
                      },
                      "maxItems": 2,
                      "minItems": 2,
                      "type": "array"
                    },
                    "kind": {
                      "const": "line"
                    }
                  },
                  "required": [
                    "kind",
                    "a",
                    "b"
                  ],
                  "type": "object"
                },
                {
                  "properties": {
                    "ccw": {
                      "type": "boolean"
                    },
                    "center": {
                      "items": {
                        "type": "number"
                      },
                      "maxItems": 2,
                      "minItems": 2,
                      "type": "array"
                    },
                    "end": {
                      "items": {
                        "type": "number"
                      },
                      "maxItems": 2,
                      "minItems": 2,
                      "type": "array"
                    },
                    "kind": {
                      "const": "arc"
                    },
                    "radius": {
                      "type": "number"
                    },
                    "start": {
                      "items": {
                        "type": "number"
                      },
                      "maxItems": 2,
                      "minItems": 2,
                      "type": "array"
                    }
                  },
                  "required": [
                    "kind",
                    "center",
                    "radius",
                    "start",
                    "end",
                    "ccw"
                  ],
                  "type": "object"
                },
                {
                  "properties": {
                    "center": {
                      "items": {
                        "type": "number"
                      },
                      "maxItems": 2,
                      "minItems": 2,
                      "type": "array"
                    },
                    "kind": {
                      "const": "circle"
                    },
                    "radius": {
                      "type": "number"
                    }
                  },
                  "required": [
                    "kind",
                    "center",
                    "radius"
                  ],
                  "type": "object"
                }
              ]
            },
            "type": "array"
          },
          "outer": {
            "description": "an outer boundary (counter-clockwise), else a hole (clockwise)",
            "type": "boolean"
          }
        },
        "required": [
          "outer",
          "edges"
        ],
        "type": "object"
      },
      "type": "array"
    }
  },
  "required": [
    "loops"
  ],
  "type": "object"
}
```

**Refusals:**

- `offset_too_small` — That offset distance is too small to make a new boundary. Send a larger distance.
- `offset_collapsed` — The shape can't absorb that offset — its boundary would collapse, cross itself, or spike out of a sharp corner. Try a smaller distance, or soften the sharpest corner.
- `compute_busy`

### `hew.compute.outline`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** kernel
- **Permission:** model.read

A part's outline in a frame's xy plane: its largest face, or its silhouette, with arcs and circles kept analytic.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "frame": {
      "description": "\"part\" (the default: hew.query.part_frame's frame) or {origin, x, y, z}, orthonormal and right-handed",
      "oneOf": [
        {
          "enum": [
            "part"
          ],
          "type": "string"
        },
        {
          "additionalProperties": false,
          "properties": {
            "origin": {
              "items": {
                "type": "number"
              },
              "maxItems": 3,
              "minItems": 3,
              "type": "array"
            },
            "x": {
              "items": {
                "type": "number"
              },
              "maxItems": 3,
              "minItems": 3,
              "type": "array"
            },
            "y": {
              "items": {
                "type": "number"
              },
              "maxItems": 3,
              "minItems": 3,
              "type": "array"
            },
            "z": {
              "items": {
                "type": "number"
              },
              "maxItems": 3,
              "minItems": 3,
              "type": "array"
            }
          },
          "required": [
            "origin",
            "x",
            "y",
            "z"
          ],
          "type": "object"
        }
      ]
    },
    "id": {
      "description": "a world node's public id",
      "type": "string"
    },
    "path": {
      "items": {
        "type": "string"
      },
      "minItems": 1,
      "type": "array"
    },
    "which": {
      "description": "largest_face: the loops of the part's largest face; projection: the silhouette seen along the frame's z",
      "enum": [
        "largest_face",
        "projection"
      ],
      "type": "string"
    }
  },
  "required": [
    "which"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "loops": {
      "items": {
        "properties": {
          "edges": {
            "items": {
              "oneOf": [
                {
                  "properties": {
                    "a": {
                      "items": {
                        "type": "number"
                      },
                      "maxItems": 2,
                      "minItems": 2,
                      "type": "array"
                    },
                    "b": {
                      "items": {
                        "type": "number"
                      },
                      "maxItems": 2,
                      "minItems": 2,
                      "type": "array"
                    },
                    "kind": {
                      "const": "line"
                    }
                  },
                  "required": [
                    "kind",
                    "a",
                    "b"
                  ],
                  "type": "object"
                },
                {
                  "properties": {
                    "ccw": {
                      "type": "boolean"
                    },
                    "center": {
                      "items": {
                        "type": "number"
                      },
                      "maxItems": 2,
                      "minItems": 2,
                      "type": "array"
                    },
                    "end": {
                      "items": {
                        "type": "number"
                      },
                      "maxItems": 2,
                      "minItems": 2,
                      "type": "array"
                    },
                    "kind": {
                      "const": "arc"
                    },
                    "radius": {
                      "type": "number"
                    },
                    "start": {
                      "items": {
                        "type": "number"
                      },
                      "maxItems": 2,
                      "minItems": 2,
                      "type": "array"
                    }
                  },
                  "required": [
                    "kind",
                    "center",
                    "radius",
                    "start",
                    "end",
                    "ccw"
                  ],
                  "type": "object"
                },
                {
                  "properties": {
                    "center": {
                      "items": {
                        "type": "number"
                      },
                      "maxItems": 2,
                      "minItems": 2,
                      "type": "array"
                    },
                    "kind": {
                      "const": "circle"
                    },
                    "radius": {
                      "type": "number"
                    }
                  },
                  "required": [
                    "kind",
                    "center",
                    "radius"
                  ],
                  "type": "object"
                }
              ]
            },
            "type": "array"
          },
          "outer": {
            "description": "an outer boundary (counter-clockwise), else a hole (clockwise)",
            "type": "boolean"
          }
        },
        "required": [
          "outer",
          "edges"
        ],
        "type": "object"
      },
      "type": "array"
    }
  },
  "required": [
    "loops"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `unknown_occurrence`
- `invalid_frame` — That frame is not a valid right-handed set of axes. Give three unit-length, mutually perpendicular directions.
- `no_part_frame` — That part has no faces to measure.
- `compute_busy`
- `compute_too_large`
- `too_many_occurrences` — This model has more placed parts than Hew can list at once.

### `hew.compute.project`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** kernel
- **Permission:** model.read

A single part's flat drawing on a plane, its faces grouped by depth into layers (not available yet).

> **Not yet implemented.** Every call answers the `unimplemented` refusal (docs/agents/HEW_API.md §14's burn-down posture).

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "plane": {
      "additionalProperties": false,
      "description": "world coordinates",
      "properties": {
        "normal": {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        },
        "origin": {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        }
      },
      "required": [
        "origin",
        "normal"
      ],
      "type": "object"
    },
    "solid": {
      "description": "SolidSpec: {id|path, pose?} (exactly one object), {prism: {plane, loops, distance}} (first loop outer, the rest holes), or {box: {min, max, pose?}}",
      "oneOf": [
        {
          "additionalProperties": false,
          "properties": {
            "id": {
              "type": "string"
            },
            "pose": {
              "description": "row-major 3×4; replaces the world pose; a mirroring pose refuses mirrored_pose",
              "items": {
                "type": "number"
              },
              "maxItems": 12,
              "minItems": 12,
              "type": "array"
            }
          },
          "required": [
            "id"
          ],
          "type": "object"
        },
        {
          "additionalProperties": false,
          "properties": {
            "path": {
              "items": {
                "type": "string"
              },
              "minItems": 1,
              "type": "array"
            },
            "pose": {
              "description": "row-major 3×4; replaces the world pose; a mirroring pose refuses mirrored_pose",
              "items": {
                "type": "number"
              },
              "maxItems": 12,
              "minItems": 12,
              "type": "array"
            }
          },
          "required": [
            "path"
          ],
          "type": "object"
        },
        {
          "additionalProperties": false,
          "properties": {
            "prism": {
              "additionalProperties": false,
              "properties": {
                "distance": {
                  "type": "number"
                },
                "loops": {
                  "items": {
                    "items": {
                      "items": {
                        "type": "number"
                      },
                      "maxItems": 3,
                      "minItems": 3,
                      "type": "array"
                    },
                    "minItems": 3,
                    "type": "array"
                  },
                  "minItems": 1,
                  "type": "array"
                },
                "plane": {
                  "additionalProperties": false,
                  "description": "world coordinates",
                  "properties": {
                    "normal": {
                      "items": {
                        "type": "number"
                      },
                      "maxItems": 3,
                      "minItems": 3,
                      "type": "array"
                    },
                    "origin": {
                      "items": {
                        "type": "number"
                      },
                      "maxItems": 3,
                      "minItems": 3,
                      "type": "array"
                    }
                  },
                  "required": [
                    "origin",
                    "normal"
                  ],
                  "type": "object"
                }
              },
              "required": [
                "plane",
                "loops",
                "distance"
              ],
              "type": "object"
            }
          },
          "required": [
            "prism"
          ],
          "type": "object"
        },
        {
          "additionalProperties": false,
          "properties": {
            "box": {
              "additionalProperties": false,
              "properties": {
                "max": {
                  "items": {
                    "type": "number"
                  },
                  "maxItems": 3,
                  "minItems": 3,
                  "type": "array"
                },
                "min": {
                  "items": {
                    "type": "number"
                  },
                  "maxItems": 3,
                  "minItems": 3,
                  "type": "array"
                },
                "pose": {
                  "description": "row-major 3×4; replaces the world pose; a mirroring pose refuses mirrored_pose",
                  "items": {
                    "type": "number"
                  },
                  "maxItems": 12,
                  "minItems": 12,
                  "type": "array"
                }
              },
              "required": [
                "min",
                "max"
              ],
              "type": "object"
            }
          },
          "required": [
            "box"
          ],
          "type": "object"
        }
      ]
    },
    "want": {
      "items": {
        "enum": [
          "outline",
          "layers"
        ],
        "type": "string"
      },
      "type": "array"
    }
  },
  "required": [
    "solid",
    "plane"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "layers": {
      "items": {
        "properties": {
          "depth": {
            "type": "number"
          },
          "loops": {
            "items": {
              "properties": {
                "edges": {
                  "items": {
                    "properties": {
                      "a": {
                        "items": {
                          "type": "number"
                        },
                        "maxItems": 2,
                        "minItems": 2,
                        "type": "array"
                      },
                      "b": {
                        "items": {
                          "type": "number"
                        },
                        "maxItems": 2,
                        "minItems": 2,
                        "type": "array"
                      },
                      "kind": {
                        "type": "string"
                      }
                    },
                    "type": "object"
                  },
                  "type": "array"
                },
                "outer": {
                  "type": "boolean"
                }
              },
              "required": [
                "outer",
                "edges"
              ],
              "type": "object"
            },
            "type": "array"
          }
        },
        "required": [
          "depth",
          "loops"
        ],
        "type": "object"
      },
      "type": "array"
    },
    "outline": {
      "items": {
        "properties": {
          "edges": {
            "items": {
              "properties": {
                "a": {
                  "items": {
                    "type": "number"
                  },
                  "maxItems": 2,
                  "minItems": 2,
                  "type": "array"
                },
                "b": {
                  "items": {
                    "type": "number"
                  },
                  "maxItems": 2,
                  "minItems": 2,
                  "type": "array"
                },
                "kind": {
                  "type": "string"
                }
              },
              "type": "object"
            },
            "type": "array"
          },
          "outer": {
            "type": "boolean"
          }
        },
        "required": [
          "outer",
          "edges"
        ],
        "type": "object"
      },
      "type": "array"
    }
  },
  "type": "object"
}
```

**Refusals:**

- `unimplemented`

### `hew.compute.shells`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** kernel
- **Permission:** model.read

Split a solid into its connected pieces without touching the document.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "solid": {
      "description": "SolidSpec: {id|path, pose?} (exactly one object), {prism: {plane, loops, distance}} (first loop outer, the rest holes), or {box: {min, max, pose?}}",
      "oneOf": [
        {
          "additionalProperties": false,
          "properties": {
            "id": {
              "type": "string"
            },
            "pose": {
              "description": "row-major 3×4; replaces the world pose; a mirroring pose refuses mirrored_pose",
              "items": {
                "type": "number"
              },
              "maxItems": 12,
              "minItems": 12,
              "type": "array"
            }
          },
          "required": [
            "id"
          ],
          "type": "object"
        },
        {
          "additionalProperties": false,
          "properties": {
            "path": {
              "items": {
                "type": "string"
              },
              "minItems": 1,
              "type": "array"
            },
            "pose": {
              "description": "row-major 3×4; replaces the world pose; a mirroring pose refuses mirrored_pose",
              "items": {
                "type": "number"
              },
              "maxItems": 12,
              "minItems": 12,
              "type": "array"
            }
          },
          "required": [
            "path"
          ],
          "type": "object"
        },
        {
          "additionalProperties": false,
          "properties": {
            "prism": {
              "additionalProperties": false,
              "properties": {
                "distance": {
                  "type": "number"
                },
                "loops": {
                  "items": {
                    "items": {
                      "items": {
                        "type": "number"
                      },
                      "maxItems": 3,
                      "minItems": 3,
                      "type": "array"
                    },
                    "minItems": 3,
                    "type": "array"
                  },
                  "minItems": 1,
                  "type": "array"
                },
                "plane": {
                  "additionalProperties": false,
                  "description": "world coordinates",
                  "properties": {
                    "normal": {
                      "items": {
                        "type": "number"
                      },
                      "maxItems": 3,
                      "minItems": 3,
                      "type": "array"
                    },
                    "origin": {
                      "items": {
                        "type": "number"
                      },
                      "maxItems": 3,
                      "minItems": 3,
                      "type": "array"
                    }
                  },
                  "required": [
                    "origin",
                    "normal"
                  ],
                  "type": "object"
                }
              },
              "required": [
                "plane",
                "loops",
                "distance"
              ],
              "type": "object"
            }
          },
          "required": [
            "prism"
          ],
          "type": "object"
        },
        {
          "additionalProperties": false,
          "properties": {
            "box": {
              "additionalProperties": false,
              "properties": {
                "max": {
                  "items": {
                    "type": "number"
                  },
                  "maxItems": 3,
                  "minItems": 3,
                  "type": "array"
                },
                "min": {
                  "items": {
                    "type": "number"
                  },
                  "maxItems": 3,
                  "minItems": 3,
                  "type": "array"
                },
                "pose": {
                  "description": "row-major 3×4; replaces the world pose; a mirroring pose refuses mirrored_pose",
                  "items": {
                    "type": "number"
                  },
                  "maxItems": 12,
                  "minItems": 12,
                  "type": "array"
                }
              },
              "required": [
                "min",
                "max"
              ],
              "type": "object"
            }
          },
          "required": [
            "box"
          ],
          "type": "object"
        }
      ]
    },
    "want_mesh": {
      "description": "answer each piece's mesh too; defaults to false",
      "type": "boolean"
    }
  },
  "required": [
    "solid"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "count": {
      "minimum": 0,
      "type": "integer"
    },
    "shells": {
      "items": {
        "properties": {
          "measure": {
            "properties": {
              "area": {
                "description": "square meters, holes subtracted",
                "type": "number"
              },
              "bbox": {
                "properties": {
                  "max": {
                    "items": {
                      "type": "number"
                    },
                    "maxItems": 3,
                    "minItems": 3,
                    "type": "array"
                  },
                  "min": {
                    "items": {
                      "type": "number"
                    },
                    "maxItems": 3,
                    "minItems": 3,
                    "type": "array"
                  }
                },
                "required": [
                  "min",
                  "max"
                ],
                "type": [
                  "object",
                  "null"
                ]
              },
              "volume": {
                "description": "cubic meters; null for an object that is not watertight",
                "type": [
                  "number",
                  "null"
                ]
              }
            },
            "required": [
              "volume",
              "area",
              "bbox"
            ],
            "type": "object"
          },
          "mesh": {
            "additionalProperties": false,
            "properties": {
              "face_indices_base64": {
                "description": "u32 little-endian per triangle: the face's index in hew.query.topology's faces, plus its part's face_index_base",
                "type": "string"
              },
              "indices_base64": {
                "description": "u32 little-endian, three per triangle, counter-clockwise from outside",
                "type": "string"
              },
              "normals_base64": {
                "description": "f32 little-endian xyz per vertex, unit length",
                "type": "string"
              },
              "parts": {
                "items": {
                  "additionalProperties": false,
                  "properties": {
                    "face_index_base": {
                      "minimum": 0,
                      "type": "integer"
                    },
                    "id": {
                      "description": "null on a computed mesh",
                      "type": [
                        "string",
                        "null"
                      ]
                    },
                    "index_base": {
                      "minimum": 0,
                      "type": "integer"
                    },
                    "index_count": {
                      "minimum": 0,
                      "type": "integer"
                    }
                  },
                  "required": [
                    "id",
                    "face_index_base",
                    "index_base",
                    "index_count"
                  ],
                  "type": "object"
                },
                "type": "array"
              },
              "positions_base64": {
                "description": "f32 little-endian xyz per vertex",
                "type": "string"
              },
              "triangle_count": {
                "minimum": 0,
                "type": "integer"
              },
              "vertex_count": {
                "minimum": 0,
                "type": "integer"
              }
            },
            "required": [
              "vertex_count",
              "triangle_count",
              "positions_base64",
              "normals_base64",
              "indices_base64",
              "face_indices_base64",
              "parts"
            ],
            "type": "object"
          }
        },
        "required": [
          "measure"
        ],
        "type": "object"
      },
      "type": "array"
    }
  },
  "required": [
    "count",
    "shells"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `unknown_occurrence`
- `not_an_object`
- `mirrored_pose`
- `compute_busy`
- `compute_too_large`
- `mesh_too_large`
- `face_not_flat` — That shape is too far from the origin, or would be stretched too far, for its faces to stay flat, so it was refused. Try moving it closer to the origin, or use a smaller change.

### `hew.compute.slice`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** kernel
- **Permission:** model.read

Cut a solid by a plane without touching the document; answers both pieces.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "plane": {
      "additionalProperties": false,
      "description": "world coordinates",
      "properties": {
        "normal": {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        },
        "origin": {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        }
      },
      "required": [
        "origin",
        "normal"
      ],
      "type": "object"
    },
    "solid": {
      "description": "SolidSpec: {id|path, pose?} (exactly one object), {prism: {plane, loops, distance}} (first loop outer, the rest holes), or {box: {min, max, pose?}}",
      "oneOf": [
        {
          "additionalProperties": false,
          "properties": {
            "id": {
              "type": "string"
            },
            "pose": {
              "description": "row-major 3×4; replaces the world pose; a mirroring pose refuses mirrored_pose",
              "items": {
                "type": "number"
              },
              "maxItems": 12,
              "minItems": 12,
              "type": "array"
            }
          },
          "required": [
            "id"
          ],
          "type": "object"
        },
        {
          "additionalProperties": false,
          "properties": {
            "path": {
              "items": {
                "type": "string"
              },
              "minItems": 1,
              "type": "array"
            },
            "pose": {
              "description": "row-major 3×4; replaces the world pose; a mirroring pose refuses mirrored_pose",
              "items": {
                "type": "number"
              },
              "maxItems": 12,
              "minItems": 12,
              "type": "array"
            }
          },
          "required": [
            "path"
          ],
          "type": "object"
        },
        {
          "additionalProperties": false,
          "properties": {
            "prism": {
              "additionalProperties": false,
              "properties": {
                "distance": {
                  "type": "number"
                },
                "loops": {
                  "items": {
                    "items": {
                      "items": {
                        "type": "number"
                      },
                      "maxItems": 3,
                      "minItems": 3,
                      "type": "array"
                    },
                    "minItems": 3,
                    "type": "array"
                  },
                  "minItems": 1,
                  "type": "array"
                },
                "plane": {
                  "additionalProperties": false,
                  "description": "world coordinates",
                  "properties": {
                    "normal": {
                      "items": {
                        "type": "number"
                      },
                      "maxItems": 3,
                      "minItems": 3,
                      "type": "array"
                    },
                    "origin": {
                      "items": {
                        "type": "number"
                      },
                      "maxItems": 3,
                      "minItems": 3,
                      "type": "array"
                    }
                  },
                  "required": [
                    "origin",
                    "normal"
                  ],
                  "type": "object"
                }
              },
              "required": [
                "plane",
                "loops",
                "distance"
              ],
              "type": "object"
            }
          },
          "required": [
            "prism"
          ],
          "type": "object"
        },
        {
          "additionalProperties": false,
          "properties": {
            "box": {
              "additionalProperties": false,
              "properties": {
                "max": {
                  "items": {
                    "type": "number"
                  },
                  "maxItems": 3,
                  "minItems": 3,
                  "type": "array"
                },
                "min": {
                  "items": {
                    "type": "number"
                  },
                  "maxItems": 3,
                  "minItems": 3,
                  "type": "array"
                },
                "pose": {
                  "description": "row-major 3×4; replaces the world pose; a mirroring pose refuses mirrored_pose",
                  "items": {
                    "type": "number"
                  },
                  "maxItems": 12,
                  "minItems": 12,
                  "type": "array"
                }
              },
              "required": [
                "min",
                "max"
              ],
              "type": "object"
            }
          },
          "required": [
            "box"
          ],
          "type": "object"
        }
      ]
    },
    "want": {
      "description": "the result blocks to answer; defaults to [\"measure\"]",
      "items": {
        "enum": [
          "mesh",
          "topology",
          "measure",
          "shells"
        ],
        "type": "string"
      },
      "type": "array"
    }
  },
  "required": [
    "solid",
    "plane"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "description": "positive is the piece on the side the plane normal points to",
  "properties": {
    "negative": {
      "properties": {
        "measure": {
          "properties": {
            "area": {
              "description": "square meters, holes subtracted",
              "type": "number"
            },
            "bbox": {
              "properties": {
                "max": {
                  "items": {
                    "type": "number"
                  },
                  "maxItems": 3,
                  "minItems": 3,
                  "type": "array"
                },
                "min": {
                  "items": {
                    "type": "number"
                  },
                  "maxItems": 3,
                  "minItems": 3,
                  "type": "array"
                }
              },
              "required": [
                "min",
                "max"
              ],
              "type": [
                "object",
                "null"
              ]
            },
            "volume": {
              "description": "cubic meters; null for an object that is not watertight",
              "type": [
                "number",
                "null"
              ]
            }
          },
          "required": [
            "volume",
            "area",
            "bbox"
          ],
          "type": "object"
        },
        "mesh": {
          "additionalProperties": false,
          "properties": {
            "face_indices_base64": {
              "description": "u32 little-endian per triangle: the face's index in hew.query.topology's faces, plus its part's face_index_base",
              "type": "string"
            },
            "indices_base64": {
              "description": "u32 little-endian, three per triangle, counter-clockwise from outside",
              "type": "string"
            },
            "normals_base64": {
              "description": "f32 little-endian xyz per vertex, unit length",
              "type": "string"
            },
            "parts": {
              "items": {
                "additionalProperties": false,
                "properties": {
                  "face_index_base": {
                    "minimum": 0,
                    "type": "integer"
                  },
                  "id": {
                    "description": "null on a computed mesh",
                    "type": [
                      "string",
                      "null"
                    ]
                  },
                  "index_base": {
                    "minimum": 0,
                    "type": "integer"
                  },
                  "index_count": {
                    "minimum": 0,
                    "type": "integer"
                  }
                },
                "required": [
                  "id",
                  "face_index_base",
                  "index_base",
                  "index_count"
                ],
                "type": "object"
              },
              "type": "array"
            },
            "positions_base64": {
              "description": "f32 little-endian xyz per vertex",
              "type": "string"
            },
            "triangle_count": {
              "minimum": 0,
              "type": "integer"
            },
            "vertex_count": {
              "minimum": 0,
              "type": "integer"
            }
          },
          "required": [
            "vertex_count",
            "triangle_count",
            "positions_base64",
            "normals_base64",
            "indices_base64",
            "face_indices_base64",
            "parts"
          ],
          "type": "object"
        },
        "shells": {
          "description": "connected pieces in the result",
          "minimum": 0,
          "type": "integer"
        },
        "topology": {
          "additionalProperties": false,
          "properties": {
            "edges": {
              "items": {
                "description": "{index, a, b (vertex indices), faces: [face indices, 1 or 2], curve: {kind: \"circle\", center, axis, radius} | null, attrs: the edge's attribute dictionary, {} for none}",
                "type": "object"
              },
              "type": "array"
            },
            "faces": {
              "items": {
                "description": "{index, plane: {point, normal}, outer: [vertex indices], holes: [[...]], material, back_material, surface: {kind: \"cylinder\", axis_point, axis, radius} | null, area, attrs: the face's attribute dictionary, {} for none}",
                "type": "object"
              },
              "type": "array"
            },
            "object": {
              "description": "null on a computed solid",
              "type": [
                "string",
                "null"
              ]
            },
            "vertices": {
              "items": {
                "items": {
                  "type": "number"
                },
                "maxItems": 3,
                "minItems": 3,
                "type": "array"
              },
              "type": "array"
            }
          },
          "required": [
            "object",
            "vertices",
            "faces",
            "edges"
          ],
          "type": "object"
        }
      },
      "required": [],
      "type": "object"
    },
    "positive": {
      "properties": {
        "measure": {
          "properties": {
            "area": {
              "description": "square meters, holes subtracted",
              "type": "number"
            },
            "bbox": {
              "properties": {
                "max": {
                  "items": {
                    "type": "number"
                  },
                  "maxItems": 3,
                  "minItems": 3,
                  "type": "array"
                },
                "min": {
                  "items": {
                    "type": "number"
                  },
                  "maxItems": 3,
                  "minItems": 3,
                  "type": "array"
                }
              },
              "required": [
                "min",
                "max"
              ],
              "type": [
                "object",
                "null"
              ]
            },
            "volume": {
              "description": "cubic meters; null for an object that is not watertight",
              "type": [
                "number",
                "null"
              ]
            }
          },
          "required": [
            "volume",
            "area",
            "bbox"
          ],
          "type": "object"
        },
        "mesh": {
          "additionalProperties": false,
          "properties": {
            "face_indices_base64": {
              "description": "u32 little-endian per triangle: the face's index in hew.query.topology's faces, plus its part's face_index_base",
              "type": "string"
            },
            "indices_base64": {
              "description": "u32 little-endian, three per triangle, counter-clockwise from outside",
              "type": "string"
            },
            "normals_base64": {
              "description": "f32 little-endian xyz per vertex, unit length",
              "type": "string"
            },
            "parts": {
              "items": {
                "additionalProperties": false,
                "properties": {
                  "face_index_base": {
                    "minimum": 0,
                    "type": "integer"
                  },
                  "id": {
                    "description": "null on a computed mesh",
                    "type": [
                      "string",
                      "null"
                    ]
                  },
                  "index_base": {
                    "minimum": 0,
                    "type": "integer"
                  },
                  "index_count": {
                    "minimum": 0,
                    "type": "integer"
                  }
                },
                "required": [
                  "id",
                  "face_index_base",
                  "index_base",
                  "index_count"
                ],
                "type": "object"
              },
              "type": "array"
            },
            "positions_base64": {
              "description": "f32 little-endian xyz per vertex",
              "type": "string"
            },
            "triangle_count": {
              "minimum": 0,
              "type": "integer"
            },
            "vertex_count": {
              "minimum": 0,
              "type": "integer"
            }
          },
          "required": [
            "vertex_count",
            "triangle_count",
            "positions_base64",
            "normals_base64",
            "indices_base64",
            "face_indices_base64",
            "parts"
          ],
          "type": "object"
        },
        "shells": {
          "description": "connected pieces in the result",
          "minimum": 0,
          "type": "integer"
        },
        "topology": {
          "additionalProperties": false,
          "properties": {
            "edges": {
              "items": {
                "description": "{index, a, b (vertex indices), faces: [face indices, 1 or 2], curve: {kind: \"circle\", center, axis, radius} | null, attrs: the edge's attribute dictionary, {} for none}",
                "type": "object"
              },
              "type": "array"
            },
            "faces": {
              "items": {
                "description": "{index, plane: {point, normal}, outer: [vertex indices], holes: [[...]], material, back_material, surface: {kind: \"cylinder\", axis_point, axis, radius} | null, area, attrs: the face's attribute dictionary, {} for none}",
                "type": "object"
              },
              "type": "array"
            },
            "object": {
              "description": "null on a computed solid",
              "type": [
                "string",
                "null"
              ]
            },
            "vertices": {
              "items": {
                "items": {
                  "type": "number"
                },
                "maxItems": 3,
                "minItems": 3,
                "type": "array"
              },
              "type": "array"
            }
          },
          "required": [
            "object",
            "vertices",
            "faces",
            "edges"
          ],
          "type": "object"
        }
      },
      "required": [],
      "type": "object"
    },
    "tidied": {
      "description": "present only when the boolean's cut left faces narrower than feature_min (0.1 µm): it merged them into their neighbors, moving no point farther than twice feature_min, or kept them when merging could not give a valid solid. Several booleans in one command sum",
      "properties": {
        "faces_split": {
          "description": "faces split into flat triangles because a moved point bent them",
          "minimum": 0,
          "type": "integer"
        },
        "feature_min": {
          "description": "meters: 1e-7",
          "type": "number"
        },
        "max_move": {
          "description": "meters, at most twice feature_min",
          "minimum": 0,
          "type": "number"
        },
        "points_moved": {
          "minimum": 0,
          "type": "integer"
        },
        "sites": {
          "description": "one point per place something was merged, the first 16: world coordinates, except where the boolean ran in a definition's own geometry (a push_pull on a definition member, a rejoin of a definition's pieces), which reports the definition's coordinates",
          "items": {
            "items": {
              "type": "number"
            },
            "maxItems": 3,
            "minItems": 3,
            "type": "array"
          },
          "maxItems": 16,
          "type": "array"
        },
        "sites_total": {
          "minimum": 0,
          "type": "integer"
        },
        "slivers_kept": {
          "description": "faces under feature_min the result still holds",
          "minimum": 0,
          "type": "integer"
        },
        "slivers_merged": {
          "description": "faces under feature_min the merge removed",
          "minimum": 0,
          "type": "integer"
        }
      },
      "required": [
        "slivers_merged",
        "slivers_kept",
        "points_moved",
        "max_move",
        "faces_split",
        "sites",
        "sites_total",
        "feature_min"
      ],
      "type": "object"
    }
  },
  "required": [
    "positive",
    "negative"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `unknown_occurrence`
- `not_an_object`
- `mirrored_pose`
- `compute_busy`
- `compute_too_large`
- `mesh_too_large`
- `face_not_flat` — That shape is too far from the origin, or would be stretched too far, for its faces to stay flat, so it was refused. Try moving it closer to the origin, or use a smaller change.
- `not_solid` — Only a solid can be sliced. To make it solid, select it and choose Object ▸ Make Solid…
- `plane_misses_solid` — The slicing plane doesn't pass through the object. Position the cut so it goes through the solid.
- `degenerate` — The cut lines up exactly with an existing face or edge, so it wouldn't create two pieces. Move the cut slightly.

### `hew.compute.stretch`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** kernel
- **Permission:** model.read

Preview a section stretch of parts along one axis of a frame (not available yet).

> **Not yet implemented.** Every call answers the `unimplemented` refusal (docs/agents/HEW_API.md §14's burn-down posture).

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "axis": {
      "enum": [
        0,
        1,
        2
      ],
      "type": "integer"
    },
    "cutters": {
      "oneOf": [
        {
          "items": {
            "type": "number"
          },
          "type": "array"
        },
        {
          "additionalProperties": false,
          "properties": {
            "positions": {
              "items": {
                "type": "number"
              },
              "type": "array"
            }
          },
          "required": [
            "positions"
          ],
          "type": "object"
        }
      ]
    },
    "dimension": {
      "type": "number"
    },
    "distance": {
      "type": "number"
    },
    "frame": {
      "oneOf": [
        {
          "enum": [
            "active",
            "context",
            "entity"
          ],
          "type": "string"
        },
        {
          "additionalProperties": false,
          "properties": {
            "origin": {
              "items": {
                "type": "number"
              },
              "maxItems": 3,
              "minItems": 3,
              "type": "array"
            },
            "x": {
              "items": {
                "type": "number"
              },
              "maxItems": 3,
              "minItems": 3,
              "type": "array"
            },
            "y": {
              "items": {
                "type": "number"
              },
              "maxItems": 3,
              "minItems": 3,
              "type": "array"
            },
            "z": {
              "items": {
                "type": "number"
              },
              "maxItems": 3,
              "minItems": 3,
              "type": "array"
            }
          },
          "required": [
            "origin",
            "x",
            "y",
            "z"
          ],
          "type": "object"
        }
      ]
    },
    "mode": {
      "oneOf": [
        {
          "enum": [
            "end",
            "centered"
          ],
          "type": "string"
        },
        {
          "additionalProperties": false,
          "properties": {
            "interior": {
              "minimum": 0,
              "type": "integer"
            }
          },
          "required": [
            "interior"
          ],
          "type": "object"
        }
      ]
    },
    "paths": {
      "items": {
        "oneOf": [
          {
            "type": "string"
          },
          {
            "additionalProperties": false,
            "properties": {
              "path": {
                "items": {
                  "type": "string"
                },
                "minItems": 1,
                "type": "array"
              }
            },
            "required": [
              "path"
            ],
            "type": "object"
          }
        ]
      },
      "type": "array"
    }
  },
  "required": [
    "paths",
    "axis"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "applied": {
      "type": "number"
    },
    "cutters": {
      "items": {
        "type": "number"
      },
      "type": "array"
    },
    "max_compression": {
      "type": "number"
    }
  },
  "type": "object"
}
```

**Refusals:**

- `unimplemented`

## hew.context

### `hew.context.enter`

- **Version:** 1
- **Tier:** Required
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Open a group/component editing frame (transaction-balanced only).

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "id": {
      "type": "string"
    }
  },
  "required": [
    "id"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `explode_session_open` — This component is already open for editing further out. Exit back to that level instead of entering it again, and exit every level before saving.
- `explode_session_nested_group` — This group is nested inside another one, so it can't be opened for editing directly. Enter its enclosing group first, then drill down to this one.
- `explode_session_pose_unsupported` — This instance is scaled unevenly, so it can't be opened for direct editing. Even out its scale first.
- `explode_session_grouped_instance` — This instance sits inside a group, so it opens in the in-context editing mode instead.
- `unknown_group` — That group is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_instance` — That component instance is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `face_not_flat` — That shape is too far from the origin, or would be stretched too far, for its faces to stay flat, so it was refused. Try moving it closer to the origin, or use a smaller change.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.context.exit`

- **Version:** 1
- **Tier:** Required
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Close the innermost frame this envelope opened.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `explode_session_not_open` — No component is currently open for editing.
- `face_not_flat` — That shape is too far from the origin, or would be stretched too far, for its faces to stay flat, so it was refused. Try moving it closer to the origin, or use a smaller change.

## hew.doc

### `hew.doc.attach`

- **Version:** 1
- **Tier:** Required
- **Class:** solitary
- **Served:** kernel
- **Permission:** always

Bind this connection to one open document, named by `document` (id, path, label, or title; see hew.meta.documents). With no `document`, the connection's current document.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "document": {
      "description": "a document id (doc_N), or its exact path, label, or title when unambiguous",
      "type": "string"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "document": {
      "properties": {
        "attached": {
          "description": "this is the connection's current document",
          "type": "boolean"
        },
        "dirty": {
          "type": "boolean"
        },
        "document_id": {
          "description": "the persistent UUID the document's file carries (lowercase, hyphenated); null until the document is first saved",
          "type": [
            "string",
            "null"
          ]
        },
        "front": {
          "description": "this is the user's front-most document window",
          "type": "boolean"
        },
        "id": {
          "description": "doc_N, unique for the host's lifetime and never reused",
          "type": "string"
        },
        "label": {
          "description": "the client-chosen label given at hew.doc.new/open, if any",
          "type": "string"
        },
        "path": {
          "description": "the file last opened from or saved to; null while unsaved",
          "type": [
            "string",
            "null"
          ]
        },
        "title": {
          "type": "string"
        }
      },
      "required": [
        "id",
        "title",
        "path",
        "dirty",
        "document_id"
      ],
      "type": "object"
    }
  },
  "type": "object"
}
```

**Refusals:**

- `unknown_document`
- `ambiguous_document`
- `document_not_granted`

### `hew.doc.close`

- **Version:** 1
- **Tier:** Standard
- **Class:** solitary
- **Served:** host
- **Permission:** documents.discard

Close an open document window (the attached one, or the named `document`). Refuses unsaved changes unless `discard` is set.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "discard": {
      "description": "close even with unsaved changes (they are lost); default false",
      "type": "boolean"
    },
    "document": {
      "type": "string"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "closed": {
      "properties": {
        "attached": {
          "description": "this is the connection's current document",
          "type": "boolean"
        },
        "dirty": {
          "type": "boolean"
        },
        "document_id": {
          "description": "the persistent UUID the document's file carries (lowercase, hyphenated); null until the document is first saved",
          "type": [
            "string",
            "null"
          ]
        },
        "front": {
          "description": "this is the user's front-most document window",
          "type": "boolean"
        },
        "id": {
          "description": "doc_N, unique for the host's lifetime and never reused",
          "type": "string"
        },
        "label": {
          "description": "the client-chosen label given at hew.doc.new/open, if any",
          "type": "string"
        },
        "path": {
          "description": "the file last opened from or saved to; null while unsaved",
          "type": [
            "string",
            "null"
          ]
        },
        "title": {
          "type": "string"
        }
      },
      "required": [
        "id",
        "title",
        "path",
        "dirty",
        "document_id"
      ],
      "type": "object"
    }
  },
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`
- `unknown_document`
- `ambiguous_document`
- `unsaved_changes`
- `last_document`
- `dry_run_host_command`
- `document_busy` — A plugin is still working on this model. Wait for it to finish, or cancel it from the notice at the top of the window.

### `hew.doc.export`

- **Version:** 1
- **Tier:** Required
- **Class:** solitary
- **Served:** host
- **Permission:** documents.save

Export the attached document — STL, 3MF, glTF/GLB, USDZ (solids only), or a SketchUp .skp ("skp", SketchUp 2026's format, or SketchUp 2027's when the model holds something only 2027 saves; "skp2027" down to "skp2013", "skp8" down to "skp3" for that version's own file) — bytes base64, or a path on hosts with filesystem access.

> **Preview parameters:** `cages`, part of the preview feature Smooth (`smooth`). A production build leaves them out of the params schema and refuses them with `preview_only`.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "cages": {
      "default": false,
      "description": "Mesh formats: export smoothed objects' cages instead of their Smooth surfaces.",
      "type": "boolean"
    },
    "compat": {
      "description": "Deprecated: name the version instead. With format \"skp\", true writes \"skp2026\" (see hew.doc.save). A SketchUp 2021 to 2027 format takes it with no effect. Refused for any other format.",
      "type": "boolean"
    },
    "format": {
      "description": "\"gltf\" is an alias for \"glb\" — every host that implements one implements both. \"skp\" is SketchUp 2026's format, or SketchUp 2027's when the model holds something only 2027 saves; \"skp2027\" down to \"skp2013\" and \"skp8\" down to \"skp3\" are that version's own file; exporting never changes the document's own file",
      "enum": [
        "stl",
        "3mf",
        "glb",
        "gltf",
        "usdz",
        "skp",
        "skp2027",
        "skp2026",
        "skp2025",
        "skp2024",
        "skp2023",
        "skp2022",
        "skp2021",
        "skp2020",
        "skp2019",
        "skp2018",
        "skp2017",
        "skp2016",
        "skp2015",
        "skp2014",
        "skp2013",
        "skp8",
        "skp7",
        "skp6",
        "skp5",
        "skp4",
        "skp3"
      ],
      "type": "string"
    },
    "path": {
      "type": "string"
    },
    "segments_per_turn": {
      "maximum": 512,
      "minimum": 8,
      "type": "integer"
    },
    "selection": {
      "description": "draw only these: node ids, occurrence locators {path}, or a definition's cmp_ id (its leaves at the identity pose)",
      "items": {
        "oneOf": [
          {
            "type": "string"
          },
          {
            "additionalProperties": false,
            "properties": {
              "path": {
                "items": {
                  "type": "string"
                },
                "minItems": 1,
                "type": "array"
              }
            },
            "required": [
              "path"
            ],
            "type": "object"
          }
        ]
      },
      "minItems": 1,
      "type": "array"
    },
    "units": {
      "description": "SketchUp formats only: the display units the file opens in (hew.view.units's formats). Absent: the host's display units (the app's preference live; meters headless).",
      "enum": [
        "m",
        "cm",
        "mm",
        "arch",
        "frac_in",
        "dec_in"
      ],
      "type": "string"
    }
  },
  "required": [
    "format"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "bytes_base64": {
      "type": "string"
    },
    "format": {
      "type": "string"
    },
    "omitted_objects": {
      "description": "present when a mesh format left open objects out, since these files hold closed solids only",
      "items": {
        "properties": {
          "id": {
            "description": "the object's id",
            "type": "string"
          },
          "name": {
            "description": "its name, when it has one",
            "type": "string"
          },
          "placements": {
            "description": "how many of its placements were left out",
            "minimum": 1,
            "type": "integer"
          }
        },
        "required": [
          "id",
          "placements"
        ],
        "type": "object"
      },
      "type": "array"
    },
    "simplified": {
      "description": "present for a .skp: what the file could not hold exactly",
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "writer_notes": {
      "description": "present for a .skp: what the chosen SketchUp version left out, one entry per kind, naming versions as \"SketchUp 2014\"",
      "items": {
        "type": "string"
      },
      "type": "array"
    }
  },
  "required": [
    "format"
  ],
  "type": "object"
}
```

**Refusals:**

- `export_failed`
- `host_capability_missing`
- `nothing_to_export`
- `save_failed`
- `unknown_entity`
- `unknown_occurrence`
- `too_many_occurrences` — This model has more placed parts than Hew can list at once.

### `hew.doc.focus`

- **Version:** 1
- **Tier:** Standard
- **Class:** solitary
- **Served:** host
- **Permission:** documents.other

Raise a document's window to the front. Every other command leaves the user's focus alone; this is the explicit opt-in.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "document": {
      "type": "string"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "document": {
      "properties": {
        "attached": {
          "description": "this is the connection's current document",
          "type": "boolean"
        },
        "dirty": {
          "type": "boolean"
        },
        "document_id": {
          "description": "the persistent UUID the document's file carries (lowercase, hyphenated); null until the document is first saved",
          "type": [
            "string",
            "null"
          ]
        },
        "front": {
          "description": "this is the user's front-most document window",
          "type": "boolean"
        },
        "id": {
          "description": "doc_N, unique for the host's lifetime and never reused",
          "type": "string"
        },
        "label": {
          "description": "the client-chosen label given at hew.doc.new/open, if any",
          "type": "string"
        },
        "path": {
          "description": "the file last opened from or saved to; null while unsaved",
          "type": [
            "string",
            "null"
          ]
        },
        "title": {
          "type": "string"
        }
      },
      "required": [
        "id",
        "title",
        "path",
        "dirty",
        "document_id"
      ],
      "type": "object"
    }
  },
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`
- `unknown_document`
- `ambiguous_document`
- `dry_run_host_command`

### `hew.doc.health`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** kernel
- **Permission:** model.read

Model health: every open object (world or component member) with its verdict, open rims and seam family, and counts by kind.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "id": {
      "description": "The same as `objects`; give one of the two, not both.",
      "type": "string"
    },
    "ids": {
      "description": "The same as `objects`; give one of the two, not both.",
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "objects": {
      "description": "obj_ ids to diagnose; omitted = every live object, component members included",
      "items": {
        "type": "string"
      },
      "type": "array"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "counts": {
      "description": "objects, solids, flat_sheets, bent_sheets, cappable, holes, mixed, non_manifold, seam_families",
      "type": "object"
    },
    "families": {
      "description": "objects an importer split from one shape, joined by shared rims",
      "items": {
        "properties": {
          "members": {
            "items": {
              "type": "string"
            },
            "type": "array"
          },
          "shared_rims": {
            "type": "integer"
          }
        },
        "type": "object"
      },
      "type": "array"
    },
    "rows": {
      "description": "one per open (non-solid) object; a component member is one row however often it is placed",
      "items": {
        "properties": {
          "accepted": {
            "description": "marked as a surface with hew.solid.mark_surface",
            "type": "boolean"
          },
          "branching_vertices": {
            "type": "integer"
          },
          "definition": {
            "description": "cmp_ id when the object is a component member",
            "type": [
              "string",
              "null"
            ]
          },
          "definition_name": {
            "type": [
              "string",
              "null"
            ]
          },
          "degenerate_faces": {
            "description": "zero-width or sub-tolerance faces on the solid; a solid is listed only when it has some",
            "type": "integer"
          },
          "faces": {
            "description": "how many faces the object has",
            "type": "integer"
          },
          "family": {
            "description": "index into families",
            "type": [
              "integer",
              "null"
            ]
          },
          "instances": {
            "description": "outermost ins_ ids that place the member",
            "items": {
              "type": "string"
            },
            "type": "array"
          },
          "islands": {
            "type": "integer"
          },
          "name": {
            "type": [
              "string",
              "null"
            ]
          },
          "object": {
            "type": "string"
          },
          "placements": {
            "type": "integer"
          },
          "rims": {
            "description": "open rims; their order is what hew.solid.cap's rims index",
            "items": {
              "properties": {
                "cappable": {
                  "description": "a face can close it: closed, planar, not the edge of a flat part of the surface, no branching vertex",
                  "type": "boolean"
                },
                "closed": {
                  "type": "boolean"
                },
                "edges": {
                  "type": "integer"
                },
                "extent": {
                  "type": "number"
                },
                "perimeter": {
                  "type": "number"
                },
                "planar": {
                  "type": "boolean"
                },
                "role": {
                  "enum": [
                    "outer",
                    "hole"
                  ],
                  "type": "string"
                },
                "shared": {
                  "description": "another row's rim coincides with it: a seam between pieces of one shape the importer split (see family)",
                  "type": "boolean"
                },
                "sheet_edge": {
                  "description": "planar, but runs along the edge of a flat part of the surface on its plane (a basin's lip), so a face there would lie on that part's back",
                  "type": "boolean"
                }
              },
              "type": "object"
            },
            "type": "array"
          },
          "verdict": {
            "properties": {
              "holes": {
                "description": "flat_sheet: holes in the sheet",
                "type": "integer"
              },
              "kind": {
                "enum": [
                  "flat_sheet",
                  "bent_sheet",
                  "cappable",
                  "holes",
                  "mixed",
                  "non_manifold"
                ],
                "type": "string"
              },
              "planar": {
                "description": "holes: how many are flat (a face can close each)",
                "type": "integer"
              },
              "warped": {
                "description": "holes: how many are not flat",
                "type": "integer"
              }
            },
            "required": [
              "kind"
            ],
            "type": "object"
          }
        },
        "required": [
          "object",
          "verdict",
          "rims",
          "accepted",
          "placements"
        ],
        "type": "object"
      },
      "type": "array"
    }
  },
  "required": [
    "rows",
    "families",
    "counts"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`

### `hew.doc.import`

- **Version:** 1
- **Tier:** Standard
- **Class:** solitary
- **Served:** host
- **Permission:** documents.save

Merge a foreign-format file (STL, glTF/GLB, COLLADA, SketchUp) into the attached document through the shared healing pipeline, or place a PNG/JPEG picture (a component holding one face painted with it, at origin/u/v, width meters wide). Additive: existing geometry is untouched.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "bytes_base64": {
      "description": "the file's bytes, for a host with no filesystem (the desktop app); `path` then only names the file. hew-cli supplies this for you",
      "type": "string"
    },
    "images": {
      "additionalProperties": {
        "type": "object"
      },
      "description": "COLLADA texture images by the uri the file uses: {bytes_base64, format: png|jpeg}",
      "type": "object"
    },
    "origin": {
      "description": "a picture's (.png/.jpg/.jpeg) lower-left corner, meters; default [0,0,0]",
      "items": {
        "type": "number"
      },
      "maxItems": 3,
      "minItems": 3,
      "type": "array"
    },
    "path": {
      "type": "string"
    },
    "u": {
      "description": "a picture's width direction; default [1,0,0]",
      "items": {
        "type": "number"
      },
      "maxItems": 3,
      "minItems": 3,
      "type": "array"
    },
    "units": {
      "enum": [
        "m",
        "mm",
        "cm",
        "in"
      ],
      "type": "string"
    },
    "v": {
      "description": "toward a picture's top (not parallel to u); default [0,1,0]",
      "items": {
        "type": "number"
      },
      "maxItems": 3,
      "minItems": 3,
      "type": "array"
    },
    "width": {
      "description": "a picture's width in meters (its height follows from its proportions); default 1",
      "exclusiveMinimum": 0,
      "type": "number"
    }
  },
  "required": [
    "path"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "report": {
      "type": "object"
    }
  },
  "required": [
    "report"
  ],
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`
- `units_required`
- `load_failed` — The Library item couldn't be read, so the part wasn't updated. The Library file may be damaged.
- `unsupported_format`

### `hew.doc.new`

- **Version:** 1
- **Tier:** Required
- **Class:** solitary
- **Served:** host
- **Permission:** documents.other

Create a fresh document. The desktop app opens it in a new window — behind the user's current one unless `focus` says otherwise — and attaches the connection to it; headless hosts replace the working document.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "focus": {
      "description": "where the new window goes; background (the default) never takes the user's focus",
      "enum": [
        "background",
        "front"
      ],
      "type": "string"
    },
    "label": {
      "description": "a name to find the document by later, resolvable by hew.doc.attach and listed by hew.meta.documents",
      "type": "string"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "document": {
      "properties": {
        "attached": {
          "description": "this is the connection's current document",
          "type": "boolean"
        },
        "dirty": {
          "type": "boolean"
        },
        "document_id": {
          "description": "the persistent UUID the document's file carries (lowercase, hyphenated); null until the document is first saved",
          "type": [
            "string",
            "null"
          ]
        },
        "front": {
          "description": "this is the user's front-most document window",
          "type": "boolean"
        },
        "id": {
          "description": "doc_N, unique for the host's lifetime and never reused",
          "type": "string"
        },
        "label": {
          "description": "the client-chosen label given at hew.doc.new/open, if any",
          "type": "string"
        },
        "path": {
          "description": "the file last opened from or saved to; null while unsaved",
          "type": [
            "string",
            "null"
          ]
        },
        "title": {
          "type": "string"
        }
      },
      "required": [
        "id",
        "title",
        "path",
        "dirty",
        "document_id"
      ],
      "type": "object"
    }
  },
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`
- `window_not_ready`
- `dry_run_host_command`
- `document_busy` — A plugin is still working on this model. Wait for it to finish, or cancel it from the notice at the top of the window.

### `hew.doc.open`

- **Version:** 1
- **Tier:** Required
- **Class:** solitary
- **Served:** host
- **Permission:** documents.other

Open a .hew or SketchUp .skp document. The desktop app opens it in a new window (or attaches to the window that already has that file open), behind the user's current window unless `focus` says otherwise; headless hosts replace the working document.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "focus": {
      "description": "where the new window goes; background (the default) never takes the user's focus",
      "enum": [
        "background",
        "front"
      ],
      "type": "string"
    },
    "label": {
      "description": "a name to find the document by later, resolvable by hew.doc.attach and listed by hew.meta.documents",
      "type": "string"
    },
    "path": {
      "description": "a .hew file, or a SketchUp .skp file when the extension is .skp; a later hew.doc.save with no format writes the same SketchUp version back",
      "type": "string"
    }
  },
  "required": [
    "path"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "already_open": {
      "description": "the file was already open in a window; the connection was attached to it instead of opening a second copy",
      "type": "boolean"
    },
    "document": {
      "properties": {
        "attached": {
          "description": "this is the connection's current document",
          "type": "boolean"
        },
        "dirty": {
          "type": "boolean"
        },
        "document_id": {
          "description": "the persistent UUID the document's file carries (lowercase, hyphenated); null until the document is first saved",
          "type": [
            "string",
            "null"
          ]
        },
        "front": {
          "description": "this is the user's front-most document window",
          "type": "boolean"
        },
        "id": {
          "description": "doc_N, unique for the host's lifetime and never reused",
          "type": "string"
        },
        "label": {
          "description": "the client-chosen label given at hew.doc.new/open, if any",
          "type": "string"
        },
        "path": {
          "description": "the file last opened from or saved to; null while unsaved",
          "type": [
            "string",
            "null"
          ]
        },
        "title": {
          "type": "string"
        }
      },
      "required": [
        "id",
        "title",
        "path",
        "dirty",
        "document_id"
      ],
      "type": "object"
    },
    "load_notes": {
      "additionalProperties": false,
      "description": "what the load changed to open the file; always present, both counts 0 for a clean file and for a file saved after such a load",
      "properties": {
        "groups_untangled": {
          "description": "group member entries removed because groups were nested inside themselves; each such group moved to the top level",
          "minimum": 0,
          "type": "integer"
        },
        "items_in_two_groups": {
          "description": "items (objects, groups, instances) listed in two groups at once, or twice in one, that were kept in one group only",
          "minimum": 0,
          "type": "integer"
        }
      },
      "required": [
        "groups_untangled",
        "items_in_two_groups"
      ],
      "type": "object"
    },
    "newer_data": {
      "allOf": [
        {
          "additionalProperties": false,
          "description": "what the document holds from a newer Hew than this build understands, kept as it is when the file is saved",
          "properties": {
            "features": {
              "items": {
                "additionalProperties": false,
                "properties": {
                  "approx": {
                    "type": "boolean"
                  },
                  "name": {
                    "description": "null for data no feature declaration claims",
                    "type": [
                      "string",
                      "null"
                    ]
                  },
                  "owners": {
                    "description": "how many entities hold data of this feature",
                    "minimum": 0,
                    "type": "integer"
                  },
                  "rule": {
                    "description": "keep: carried while its owner exists; tied: carried while the owner is unchanged; readonly: the owner is read-only",
                    "enum": [
                      "keep",
                      "tied",
                      "readonly"
                    ],
                    "type": "string"
                  },
                  "since": {
                    "description": "the release that understands the feature",
                    "type": [
                      "string",
                      "null"
                    ]
                  }
                },
                "required": [
                  "name",
                  "since",
                  "rule",
                  "approx",
                  "owners"
                ],
                "type": "object"
              },
              "type": "array"
            },
            "leftovers": {
              "description": "kept data that no longer matches the model",
              "items": {
                "additionalProperties": false,
                "properties": {
                  "feature": {
                    "type": "string"
                  },
                  "label_key": {
                    "type": "string"
                  },
                  "owner_sid": {
                    "description": "the owner's stable id; null when the document owns it",
                    "type": [
                      "string",
                      "null"
                    ]
                  }
                },
                "required": [
                  "feature",
                  "label_key",
                  "owner_sid"
                ],
                "type": "object"
              },
              "type": "array"
            },
            "readonly_owners": {
              "description": "distinct entities (or the document) holding read-only data of a feature this build does not know",
              "minimum": 0,
              "type": "integer"
            },
            "touched": {
              "description": "entities whose tied data a save now would not write",
              "minimum": 0,
              "type": "integer"
            }
          },
          "required": [
            "features",
            "leftovers",
            "touched",
            "readonly_owners"
          ],
          "type": "object"
        }
      ],
      "description": "present only when the file holds data from a newer Hew than this build understands (see hew.query.scene); an ordinary file's reply has no such key"
    }
  },
  "required": [
    "load_notes"
  ],
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`
- `load_failed` — The Library item couldn't be read, so the part wasn't updated. The Library file may be damaged.
- `open_input_limit`
- `window_not_ready`
- `dry_run_host_command`
- `document_busy` — A plugin is still working on this model. Wait for it to finish, or cancel it from the notice at the top of the window.

### `hew.doc.purge_unused`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Delete every unused material and component definition, as one undo entry.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "definitions": {
      "type": "integer"
    },
    "materials": {
      "type": "integer"
    }
  },
  "required": [
    "materials",
    "definitions"
  ],
  "type": "object"
}
```

**Refusals:** none.

### `hew.doc.revert`

- **Version:** 1
- **Tier:** Standard
- **Class:** solitary
- **Served:** host
- **Permission:** documents.discard

Revert to Saved: re-read the document's saved file in place, discarding every change since the last save. The undo and redo history is cleared and the document reads clean. Refuses `nothing_to_revert` when the document has no saved file or has no changes since the last save. There is no confirmation step: the caller is deliberate.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "document": {
      "type": "string"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`
- `load_failed` — The Library item couldn't be read, so the part wasn't updated. The Library file may be damaged.
- `nothing_to_revert`
- `unknown_document`
- `ambiguous_document`
- `dry_run_host_command`
- `document_busy` — A plugin is still working on this model. Wait for it to finish, or cancel it from the notice at the top of the window.

### `hew.doc.save`

- **Version:** 1
- **Tier:** Required
- **Class:** solitary
- **Served:** host
- **Permission:** documents.save

Save the attached document (Save / Save As) as .hew or SketchUp .skp: the file is written, the unsaved mark cleared, and the document bound to it. `copy` writes a copy without any of that. With no `path` it re-saves in place; a document with no file yet, in a host that cannot ask where, hands the bytes back instead.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "compat": {
      "description": "Deprecated: name the version instead. Where the format is \"skp\", true writes \"skp2026\" (SketchUp 2026's own file, leaving out what only SketchUp 2027 holds, each kind itemised in `writer_notes`) and the document is bound to it. A SketchUp 2021 to 2027 format takes it with no effect. Refused for \"hew\" and for SketchUp 2020 and older.",
      "type": "boolean"
    },
    "copy": {
      "description": "write a copy to `path` — the document is not rebound to it and keeps its unsaved mark; requires `path`",
      "type": "boolean"
    },
    "format": {
      "description": "\"skp\" is SketchUp 2026's format, or SketchUp 2027's when the model holds something only 2027 saves; \"skp2027\" down to \"skp2013\" and \"skp8\" down to \"skp3\" are that version's own file (SketchUp opens a file of its own version or later). Absent: a .skp path writes the working file's own SketchUp version back (a document that did not come from a .skp takes \"skp\"), any other path writes .hew, and no path uses the working file's own format. A format that contradicts the path's extension is refused (format_mismatch).",
      "enum": [
        "hew",
        "skp",
        "skp2027",
        "skp2026",
        "skp2025",
        "skp2024",
        "skp2023",
        "skp2022",
        "skp2021",
        "skp2020",
        "skp2019",
        "skp2018",
        "skp2017",
        "skp2016",
        "skp2015",
        "skp2014",
        "skp2013",
        "skp8",
        "skp7",
        "skp6",
        "skp5",
        "skp4",
        "skp3"
      ],
      "type": "string"
    },
    "path": {
      "type": "string"
    },
    "return_bytes": {
      "description": "hand the document's bytes back and write nothing: no file, no binding, no saved mark; takes no `path`",
      "type": "boolean"
    },
    "units": {
      "description": "The display units a SketchUp file opens in (hew.view.units's formats), a save back over a .skp included. Absent: a save back keeps the file's own units and a new file takes the host's display units (the app's preference live; meters headless). A .hew ignores it.",
      "enum": [
        "m",
        "cm",
        "mm",
        "arch",
        "frac_in",
        "dec_in"
      ],
      "type": "string"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "bytes_base64": {
      "type": "string"
    },
    "format": {
      "description": "the format the document was saved in",
      "enum": [
        "hew",
        "skp",
        "skp2027",
        "skp2026",
        "skp2025",
        "skp2024",
        "skp2023",
        "skp2022",
        "skp2021",
        "skp2020",
        "skp2019",
        "skp2018",
        "skp2017",
        "skp2016",
        "skp2015",
        "skp2014",
        "skp2013",
        "skp8",
        "skp7",
        "skp6",
        "skp5",
        "skp4",
        "skp3"
      ],
      "type": "string"
    },
    "simplified": {
      "description": "present for a .skp: what the file could not hold exactly",
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "writer_notes": {
      "description": "present for a .skp: what the chosen SketchUp version left out, one entry per kind, naming versions as \"SketchUp 2014\"",
      "items": {
        "type": "string"
      },
      "type": "array"
    }
  },
  "type": "object"
}
```

**Refusals:**

- `file_open_elsewhere`
- `format_mismatch`
- `host_capability_missing`
- `path_required`
- `save_failed`
- `dry_run_host_command`
- `document_busy` — A plugin is still working on this model. Wait for it to finish, or cancel it from the notice at the top of the window.

### `hew.doc.transact`

- **Version:** 1
- **Tier:** Required
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** always

Execute commands in order, atomically, as one labeled undo entry.

**Params schema:**

```json
{
  "properties": {
    "coalesce": {
      "description": "merge into the top undo entry when it was committed under the same key by a connection with this connection's identity (docs/agents/HEW_API.md §6.5)",
      "maxLength": 64,
      "minLength": 1,
      "type": "string"
    },
    "commands": {
      "items": {
        "properties": {
          "as": {
            "type": "string"
          },
          "method": {
            "type": "string"
          },
          "params": {
            "type": "object"
          }
        },
        "required": [
          "method"
        ],
        "type": "object"
      },
      "minItems": 1,
      "type": "array"
    },
    "dry_run": {
      "description": "rehearse: run the envelope on a copy of the document and answer what a commit would, changing nothing (docs/agents/HEW_API.md §6.6); needs only read permissions; no coalesce",
      "type": "boolean"
    },
    "expect_generation": {
      "description": "refuse with generation_moved, before any command runs, unless the document's history generation is this value (docs/agents/HEW_API.md §6.5)",
      "minimum": 0,
      "type": "integer"
    },
    "label": {
      "type": "string"
    }
  },
  "required": [
    "commands"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "dry_run": {
      "description": "true on a rehearsal's answer",
      "type": "boolean"
    },
    "label": {
      "type": "string"
    },
    "results": {
      "type": "array"
    }
  },
  "required": [
    "results",
    "label"
  ],
  "type": "object"
}
```

**Refusals:**

- `ref_resolution_failed`
- `generation_moved`
- `dry_run_host_command`
- `compute_busy`

## hew.entity

### `hew.entity.delete`

- **Version:** 1
- **Tier:** Required
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Delete an entity.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "id": {
      "description": "any public id; a sketch edge id (\"edg_…\") erases just that one edge — the eraser's own kernel path (Sketch::remove_edge) — as one undo entry, rather than the whole sketch",
      "type": "string"
    },
    "ids": {
      "description": "A list of ids, each acted on in order, all or nothing; give `id` or `ids`, not both.",
      "items": {
        "description": "any public id; a sketch edge id (\"edg_…\") erases just that one edge — the eraser's own kernel path (Sketch::remove_edge) — as one undo entry, rather than the whole sketch",
        "type": "string"
      },
      "minItems": 1,
      "type": "array"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_group` — That group is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_instance` — That component instance is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_sketch` — That sketch is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_guide` — That guide is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_edge` — That edge is no longer there. The model changed since it was read. Query the model again and pick a current one.
- `unknown_material` — That material is no longer in the palette. Pick another swatch.
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `definition_nested_in_definition` — This component is used inside another component's definition. Make that component's instances unique or explode them first, or delete the outer component.
- `explode_session_scope` — That isn't available while a group or component is open for editing. Exit it first, then try again.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.entity.flip`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Mirror a selection across a plane (Flip Along an axis through its center, the origin, or a point; or a given plane), in place or as one mirrored copy that links by default.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "about": {
      "description": "where an axis plane passes: center (the default, the selection's world bounding-box center), origin, or a point",
      "oneOf": [
        {
          "enum": [
            "center",
            "origin"
          ],
          "type": "string"
        },
        {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        }
      ]
    },
    "axis": {
      "description": "the mirror plane's world normal (SketchUp's Flip Along); exactly one of axis and plane",
      "enum": [
        "x",
        "y",
        "z"
      ],
      "type": "string"
    },
    "copy": {
      "additionalProperties": false,
      "description": "one mirrored copy instead of flipping in place; a linked copy is another placement at a mirrored pose",
      "properties": {
        "linked": {
          "default": true,
          "description": "true (the default on the bus, whatever the app's preference): each object or group copied becomes a set of linked copies, its copies placements of one shared solid; false: independent geometry",
          "type": "boolean"
        }
      },
      "type": "object"
    },
    "id": {
      "description": "The same as `ids`; give one of the two, not both.",
      "oneOf": [
        {
          "type": "string"
        },
        {
          "additionalProperties": false,
          "properties": {
            "path": {
              "items": {
                "type": "string"
              },
              "minItems": 1,
              "type": "array"
            }
          },
          "required": [
            "path"
          ],
          "type": "object"
        }
      ]
    },
    "ids": {
      "description": "world node and sketch ids, or occurrence locators {path: [instance, …, member]} that all reach members of one definition by the same path (the gesture is world space; every placement of the definition follows). One call is one scope: a mix refuses -32602",
      "items": {
        "oneOf": [
          {
            "type": "string"
          },
          {
            "additionalProperties": false,
            "properties": {
              "path": {
                "items": {
                  "type": "string"
                },
                "minItems": 1,
                "type": "array"
              }
            },
            "required": [
              "path"
            ],
            "type": "object"
          }
        ]
      },
      "minItems": 1,
      "type": "array"
    },
    "plane": {
      "additionalProperties": false,
      "description": "the mirror plane in world coordinates; takes no about",
      "properties": {
        "normal": {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        },
        "point": {
          "description": "a point on the plane: [x, y, z] or a derived-point locator (§5.3)"
        }
      },
      "required": [
        "point",
        "normal"
      ],
      "type": "object"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "description": "{} for a flip in place",
  "properties": {
    "ids": {
      "description": "with copy: the mirrored copies (placements for a linked copy)",
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "linked": {
      "description": "present whenever copy was given: each object or group the copy wrapped as a linked set (it keeps its id, now inside definition, placed by instance in its old spot); empty for linked: false or when every root already was a placement",
      "items": {
        "additionalProperties": false,
        "properties": {
          "definition": {
            "type": "string"
          },
          "instance": {
            "type": "string"
          },
          "source": {
            "type": "string"
          }
        },
        "required": [
          "source",
          "instance",
          "definition"
        ],
        "type": "object"
      },
      "type": "array"
    }
  },
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `sketch_copy_unsupported`
- `empty_selection` — The selection has nothing visible to transform — everything in it is hidden or empty. Unhide its contents, or select something visible.
- `duplicate_member` — The same object is in the selection twice. Reselect and try again.
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_group` — That group is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_instance` — That component instance is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_sketch` — That sketch is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_occurrence`
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `explode_session_scope` — That isn't available while a group or component is open for editing. Exit it first, then try again.
- `component_expansion_exceeded` — That would multiply past a million rendered component parts. Reduce how many copies the nested components repeat — explode or thin out a level — and try again.
- `too_many_occurrences` — This model has more placed parts than Hew can list at once.
- `singular` — That transform would scale the object down to nothing, so it was refused.
- `degenerate_axis` — The rotation axis needs two distinct points. Pick a second point further from the first.
- `degenerate_texture_frame` — That would stretch a picture or texture on the object so far it couldn't stay on its face, so it was refused. Try a smaller stretch.
- `face_not_flat` — That shape is too far from the origin, or would be stretched too far, for its faces to stay flat, so it was refused. Try moving it closer to the origin, or use a smaller change.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.entity.lock`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Lock objects, groups, and component copies so nothing about them changes until they are unlocked; locking one copy of a component or linked set locks every copy.

**Params schema:**

```json
{
  "additionalProperties": false,
  "description": "One undo step labeled Lock. Hiding, selecting, measuring, and copying a locked thing still work; edits to it refuse locked_node. Refused explode_session_scope while a component is open for editing, or when the lock would freeze an open group.",
  "properties": {
    "id": {
      "description": "The same as `targets`; give one of the two, not both.",
      "type": "string"
    },
    "ids": {
      "description": "The same as `targets`; give one of the two, not both.",
      "items": {
        "type": "string"
      },
      "maxItems": 10000,
      "minItems": 1,
      "type": "array"
    },
    "targets": {
      "description": "objects (\"obj_…\"), groups (\"grp_…\"), and component instances (\"ins_…\"); an instance stands for its definition, so every copy of it changes together",
      "items": {
        "type": "string"
      },
      "maxItems": 10000,
      "minItems": 1,
      "type": "array"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "changed": {
      "description": "how many objects, groups, and shapes changed state; 0 when all were already as asked (and no undo entry was made)",
      "minimum": 0,
      "type": "integer"
    }
  },
  "required": [
    "changed"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `not_a_node`
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_group` — That group is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_instance` — That component instance is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `explode_session_scope` — That isn't available while a group or component is open for editing. Exit it first, then try again.

### `hew.entity.move`

- **Version:** 1
- **Tier:** Required
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Translate (with copy/array forms) by vector or from→to points; ids may be paths to members of one definition, moved in world terms with every placement following.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "copy": {
      "additionalProperties": false,
      "properties": {
        "count": {
          "description": "copies at step, 2·step, …, count·step along the translation",
          "maximum": 1000,
          "minimum": 1,
          "type": "integer"
        },
        "grid": {
          "description": "a grid copy: one entry per axis; count is the number of slots along it, the original's included, so [{count: 4, step}] makes three copies. Takes the place of translation/from/to and of copy.count; the product of counts is at most 1000",
          "items": {
            "additionalProperties": false,
            "properties": {
              "count": {
                "minimum": 1,
                "type": "integer"
              },
              "step": {
                "items": {
                  "type": "number"
                },
                "maxItems": 3,
                "minItems": 3,
                "type": "array"
              }
            },
            "required": [
              "count",
              "step"
            ],
            "type": "object"
          },
          "maxItems": 3,
          "minItems": 1,
          "type": "array"
        },
        "linked": {
          "default": true,
          "description": "true (the default on the bus, whatever the app's preference): each object or group copied becomes a set of linked copies, its copies placements of one shared solid; false: independent geometry",
          "type": "boolean"
        }
      },
      "type": "object"
    },
    "from": {},
    "id": {
      "description": "The same as `ids`; give one of the two, not both.",
      "oneOf": [
        {
          "type": "string"
        },
        {
          "additionalProperties": false,
          "properties": {
            "path": {
              "items": {
                "type": "string"
              },
              "minItems": 1,
              "type": "array"
            }
          },
          "required": [
            "path"
          ],
          "type": "object"
        }
      ]
    },
    "ids": {
      "description": "world node and sketch ids, or occurrence locators {path: [instance, …, member]} that all reach members of one definition by the same path (the gesture is world space; every placement of the definition follows). One call is one scope: a mix refuses -32602",
      "items": {
        "oneOf": [
          {
            "type": "string"
          },
          {
            "additionalProperties": false,
            "properties": {
              "path": {
                "items": {
                  "type": "string"
                },
                "minItems": 1,
                "type": "array"
              }
            },
            "required": [
              "path"
            ],
            "type": "object"
          }
        ]
      },
      "minItems": 1,
      "type": "array"
    },
    "to": {},
    "translation": {
      "items": {
        "type": "number"
      },
      "maxItems": 3,
      "minItems": 3,
      "type": "array"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "ids": {
      "description": "the copies, placement-major, each placement's block in ids order; a linked copy's are placements (ins_)",
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "linked": {
      "description": "present whenever copy was given: each object or group the copy wrapped as a linked set (it keeps its id, now inside definition, placed by instance in its old spot); empty for linked: false or when every root already was a placement",
      "items": {
        "additionalProperties": false,
        "properties": {
          "definition": {
            "type": "string"
          },
          "instance": {
            "type": "string"
          },
          "source": {
            "type": "string"
          }
        },
        "required": [
          "source",
          "instance",
          "definition"
        ],
        "type": "object"
      },
      "type": "array"
    }
  },
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `mixed_selection_unsupported`
- `sketch_copy_unsupported`
- `array_count_too_large`
- `empty_selection` — The selection has nothing visible to transform — everything in it is hidden or empty. Unhide its contents, or select something visible.
- `duplicate_member` — The same object is in the selection twice. Reselect and try again.
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_group` — That group is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_instance` — That component instance is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_sketch` — That sketch is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_occurrence`
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `explode_session_scope` — That isn't available while a group or component is open for editing. Exit it first, then try again.
- `component_expansion_exceeded` — That would multiply past a million rendered component parts. Reduce how many copies the nested components repeat — explode or thin out a level — and try again.
- `face_not_flat` — That shape is too far from the origin, or would be stretched too far, for its faces to stay flat, so it was refused. Try moving it closer to the origin, or use a smaller change.
- `singular` — That transform would scale the object down to nothing, so it was refused.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.entity.rename`

- **Version:** 1
- **Tier:** Required
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Rename an entity.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "id": {
      "type": "string"
    },
    "ids": {
      "description": "A list of ids, each acted on in order, all or nothing; give `id` or `ids`, not both.",
      "items": {
        "type": "string"
      },
      "minItems": 1,
      "type": "array"
    },
    "name": {
      "type": [
        "string",
        "null"
      ]
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `rename_unsupported`
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_group` — That group is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_instance` — That component instance is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_material` — That material is no longer in the palette. Pick another swatch.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.entity.rotate`

- **Version:** 1
- **Tier:** Required
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Rotate about a pivot and axis by an angle; ids may be paths to members of one definition, turned in world terms with every placement following.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "angle": {
      "description": "radians, right-handed about axis",
      "type": "number"
    },
    "axis": {
      "items": {
        "type": "number"
      },
      "maxItems": 3,
      "minItems": 3,
      "type": "array"
    },
    "copy": {
      "additionalProperties": false,
      "properties": {
        "count": {
          "maximum": 1000,
          "minimum": 1,
          "type": "integer"
        },
        "linked": {
          "default": true,
          "description": "true (the default on the bus, whatever the app's preference): each object or group copied becomes a set of linked copies, its copies placements of one shared solid; false: independent geometry",
          "type": "boolean"
        }
      },
      "type": "object"
    },
    "id": {
      "description": "The same as `ids`; give one of the two, not both.",
      "oneOf": [
        {
          "type": "string"
        },
        {
          "additionalProperties": false,
          "properties": {
            "path": {
              "items": {
                "type": "string"
              },
              "minItems": 1,
              "type": "array"
            }
          },
          "required": [
            "path"
          ],
          "type": "object"
        }
      ]
    },
    "ids": {
      "description": "world node and sketch ids, or occurrence locators {path: [instance, …, member]} that all reach members of one definition by the same path (the gesture is world space; every placement of the definition follows). One call is one scope: a mix refuses -32602",
      "items": {
        "oneOf": [
          {
            "type": "string"
          },
          {
            "additionalProperties": false,
            "properties": {
              "path": {
                "items": {
                  "type": "string"
                },
                "minItems": 1,
                "type": "array"
              }
            },
            "required": [
              "path"
            ],
            "type": "object"
          }
        ]
      },
      "minItems": 1,
      "type": "array"
    },
    "pivot": {}
  },
  "required": [
    "pivot",
    "axis",
    "angle"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "ids": {
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "linked": {
      "description": "present whenever copy was given: each object or group the copy wrapped as a linked set (it keeps its id, now inside definition, placed by instance in its old spot); empty for linked: false or when every root already was a placement",
      "items": {
        "additionalProperties": false,
        "properties": {
          "definition": {
            "type": "string"
          },
          "instance": {
            "type": "string"
          },
          "source": {
            "type": "string"
          }
        },
        "required": [
          "source",
          "instance",
          "definition"
        ],
        "type": "object"
      },
      "type": "array"
    }
  },
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `mixed_selection_unsupported`
- `sketch_copy_unsupported`
- `array_count_too_large`
- `empty_selection` — The selection has nothing visible to transform — everything in it is hidden or empty. Unhide its contents, or select something visible.
- `duplicate_member` — The same object is in the selection twice. Reselect and try again.
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_group` — That group is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_instance` — That component instance is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_sketch` — That sketch is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_occurrence`
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `explode_session_scope` — That isn't available while a group or component is open for editing. Exit it first, then try again.
- `component_expansion_exceeded` — That would multiply past a million rendered component parts. Reduce how many copies the nested components repeat — explode or thin out a level — and try again.
- `face_not_flat` — That shape is too far from the origin, or would be stretched too far, for its faces to stay flat, so it was refused. Try moving it closer to the origin, or use a smaller change.
- `singular` — That transform would scale the object down to nothing, so it was refused.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.entity.scale`

- **Version:** 1
- **Tier:** Required
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Scale about an anchor with per-axis factors; a negative factor mirrors. ids may be paths to members of one definition, scaled in world terms with every placement following.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "anchor": {},
    "factors": {
      "items": {
        "type": "number"
      },
      "maxItems": 3,
      "minItems": 3,
      "type": "array"
    },
    "id": {
      "description": "The same as `ids`; give one of the two, not both.",
      "oneOf": [
        {
          "type": "string"
        },
        {
          "additionalProperties": false,
          "properties": {
            "path": {
              "items": {
                "type": "string"
              },
              "minItems": 1,
              "type": "array"
            }
          },
          "required": [
            "path"
          ],
          "type": "object"
        }
      ]
    },
    "ids": {
      "description": "world node and sketch ids, or occurrence locators {path: [instance, …, member]} that all reach members of one definition by the same path (the gesture is world space; every placement of the definition follows). One call is one scope: a mix refuses -32602",
      "items": {
        "oneOf": [
          {
            "type": "string"
          },
          {
            "additionalProperties": false,
            "properties": {
              "path": {
                "items": {
                  "type": "string"
                },
                "minItems": 1,
                "type": "array"
              }
            },
            "required": [
              "path"
            ],
            "type": "object"
          }
        ]
      },
      "minItems": 1,
      "type": "array"
    }
  },
  "required": [
    "anchor",
    "factors"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `mixed_selection_unsupported`
- `empty_selection` — The selection has nothing visible to transform — everything in it is hidden or empty. Unhide its contents, or select something visible.
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_group` — That group is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_instance` — That component instance is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_sketch` — That sketch is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_occurrence`
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `explode_session_scope` — That isn't available while a group or component is open for editing. Exit it first, then try again.
- `face_not_flat` — That shape is too far from the origin, or would be stretched too far, for its faces to stay flat, so it was refused. Try moving it closer to the origin, or use a smaller change.
- `singular` — That transform would scale the object down to nothing, so it was refused.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.entity.set_frame`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Set or clear the part frame override (hew.part / frame) of an object or group.

**Params schema:**

```json
{
  "additionalProperties": false,
  "description": "origin, x, and y are coordinates in the face frame hew.query.part_frame reports for the part without an override (after its [length, width, thickness] swap): origin an offset along that frame's axes, x and y unit, perpendicular directions in it. Give all three, or clear: true.",
  "properties": {
    "clear": {
      "description": "true removes the override; give it alone",
      "type": "boolean"
    },
    "id": {
      "description": "an object (\"obj_…\") or group (\"grp_…\")",
      "type": "string"
    },
    "origin": {
      "items": {
        "type": "number"
      },
      "maxItems": 3,
      "minItems": 3,
      "type": "array"
    },
    "x": {
      "items": {
        "type": "number"
      },
      "maxItems": 3,
      "minItems": 3,
      "type": "array"
    },
    "y": {
      "items": {
        "type": "number"
      },
      "maxItems": 3,
      "minItems": 3,
      "type": "array"
    }
  },
  "required": [
    "id"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "id": {
      "type": "string"
    },
    "source": {
      "description": "where hew.query.part_frame now takes the frame from",
      "enum": [
        "attribute",
        "face"
      ],
      "type": "string"
    }
  },
  "required": [
    "id",
    "source"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `not_a_part`
- `invalid_frame` — That frame is not a valid right-handed set of axes. Give three unit-length, mutually perpendicular directions.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.entity.unlock`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Unlock objects, groups, and component copies (every copy of a shared shape with them), or everything with all: true.

**Params schema:**

```json
{
  "additionalProperties": false,
  "description": "Give targets, or all: true. One undo step labeled Unlock.",
  "properties": {
    "all": {
      "description": "true unlocks every locked object, group, and shape in the document; give it alone",
      "type": "boolean"
    },
    "id": {
      "description": "The same as `targets`; give one of the two, not both.",
      "type": "string"
    },
    "ids": {
      "description": "The same as `targets`; give one of the two, not both.",
      "items": {
        "type": "string"
      },
      "maxItems": 10000,
      "minItems": 1,
      "type": "array"
    },
    "targets": {
      "description": "objects (\"obj_…\"), groups (\"grp_…\"), and component instances (\"ins_…\"); an instance stands for its definition, so every copy of it changes together",
      "items": {
        "type": "string"
      },
      "maxItems": 10000,
      "minItems": 1,
      "type": "array"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "changed": {
      "description": "how many objects, groups, and shapes changed state; 0 when all were already as asked (and no undo entry was made)",
      "minimum": 0,
      "type": "integer"
    }
  },
  "required": [
    "changed"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `not_a_node`
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_group` — That group is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_instance` — That component instance is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.

## hew.event

### `hew.event.subscribe`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** kernel
- **Permission:** always

Receive the named events on this connection as notification frames. Names the grant may not receive come back in `denied`.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "events": {
      "items": {
        "enum": [
          "document_changed",
          "selection_changed",
          "context_changed",
          "document_will_save",
          "document_saved",
          "document_opened",
          "document_closed",
          "units_changed",
          "scenes_changed",
          "tool_changed",
          "plugin_state",
          "slot_changed",
          "settings_changed",
          "ui_cancel",
          "window_closed",
          "surface_closed"
        ],
        "type": "string"
      },
      "maxItems": 32,
      "minItems": 1,
      "type": "array"
    }
  },
  "required": [
    "events"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "denied": {
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "subscribed": {
      "items": {
        "type": "string"
      },
      "type": "array"
    }
  },
  "required": [
    "subscribed",
    "denied"
  ],
  "type": "object"
}
```

**Refusals:** none.

### `hew.event.unsubscribe`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** kernel
- **Permission:** always

Stop receiving the named events on this connection.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "events": {
      "items": {
        "enum": [
          "document_changed",
          "selection_changed",
          "context_changed",
          "document_will_save",
          "document_saved",
          "document_opened",
          "document_closed",
          "units_changed",
          "scenes_changed",
          "tool_changed",
          "plugin_state",
          "slot_changed",
          "settings_changed",
          "ui_cancel",
          "window_closed",
          "surface_closed"
        ],
        "type": "string"
      },
      "maxItems": 32,
      "minItems": 1,
      "type": "array"
    }
  },
  "required": [
    "events"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "denied": {
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "subscribed": {
      "items": {
        "type": "string"
      },
      "type": "array"
    }
  },
  "required": [
    "subscribed",
    "denied"
  ],
  "type": "object"
}
```

**Refusals:** none.

## hew.files

### `hew.files.open`

- **Version:** 1
- **Tier:** Standard
- **Class:** solitary
- **Served:** host
- **Permission:** files

Ask the person to choose files for this plugin to read, in the named formats from its manifest. At most 16 files, 64 MiB each and 128 MiB together, within the 256 MiB of file and clipboard data one plugin may have in flight. The plugin never sees a path: each file comes back as its name, the first named format that lists its extension, and its bytes. The bytes travel beside the reply, so use the SDK's hew.files.open, which gives each file its bytes. Only right after the person acted in this plugin's menu item, button or window; one save or open dialog at a time per plugin. Any caller but a running plugin is refused host_capability_missing.

> **Preview.** Part of the preview feature Plugins (`plugins`). Only a preview build serves it; a production build leaves it out of every listing and refuses it with `preview_only`.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "formats": {
      "description": "at least one format id from the manifest's contributes.importFormats",
      "items": {
        "maxLength": 64,
        "minLength": 1,
        "type": "string"
      },
      "maxItems": 32,
      "type": "array"
    },
    "multiple": {
      "default": false,
      "description": "whether the person may choose more than one file",
      "type": "boolean"
    }
  },
  "required": [
    "formats"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "oneOf": [
    {
      "additionalProperties": false,
      "properties": {
        "cancelled": {
          "enum": [
            true
          ],
          "type": "boolean"
        }
      },
      "required": [
        "cancelled"
      ],
      "type": "object"
    },
    {
      "additionalProperties": false,
      "properties": {
        "cancelled": {
          "enum": [
            false
          ],
          "type": "boolean"
        },
        "files": {
          "items": {
            "additionalProperties": false,
            "properties": {
              "buffer": {
                "description": "the index of this file's bytes among the buffers that travel beside the reply; the SDK puts bytes in its place",
                "minimum": 0,
                "type": "integer"
              },
              "format_id": {
                "type": "string"
              },
              "name": {
                "type": "string"
              }
            },
            "required": [
              "name",
              "format_id",
              "buffer"
            ],
            "type": "object"
          },
          "maxItems": 16,
          "type": "array"
        }
      },
      "required": [
        "cancelled",
        "files"
      ],
      "type": "object"
    }
  ]
}
```

**Refusals:**

- `host_capability_missing`
- `no_user_activation`
- `request_pending`
- `files_format_unknown`
- `files_extension_refused`
- `files_too_many`
- `files_too_large`
- `files_quota_exceeded`
- `files_read_failed`
- `dry_run_host_command`

### `hew.files.save_target`

- **Version:** 1
- **Tier:** Standard
- **Class:** solitary
- **Served:** host
- **Permission:** files

Ask the person where to save a file this plugin makes, in one of the named formats from its manifest. The plugin never sees a path: the answer is a token for hew.files.write and the chosen format, or cancelled. A token works once, expires after 5 minutes, and does not survive the plugin stopping or the document being replaced or saved under a new identity. Only right after the person acted in this plugin's menu item, button or window; one save or open dialog at a time per plugin. Executable file names are refused. Any caller but a running plugin is refused host_capability_missing.

> **Preview.** Part of the preview feature Plugins (`plugins`). Only a preview build serves it; a production build leaves it out of every listing and refuses it with `preview_only`.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "formats": {
      "description": "at least one format id from the manifest's contributes.exportFormats",
      "items": {
        "maxLength": 64,
        "minLength": 1,
        "type": "string"
      },
      "maxItems": 8,
      "type": "array"
    },
    "suggested_name": {
      "description": "the file name the dialog starts with; Hew removes anything that is not a plain file name",
      "minLength": 1,
      "type": "string"
    }
  },
  "required": [
    "suggested_name",
    "formats"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "oneOf": [
    {
      "additionalProperties": false,
      "properties": {
        "cancelled": {
          "enum": [
            true
          ],
          "type": "boolean"
        }
      },
      "required": [
        "cancelled"
      ],
      "type": "object"
    },
    {
      "additionalProperties": false,
      "properties": {
        "cancelled": {
          "enum": [
            false
          ],
          "type": "boolean"
        },
        "format_id": {
          "description": "which of the named formats the person chose",
          "type": "string"
        },
        "token": {
          "type": "string"
        }
      },
      "required": [
        "cancelled",
        "token",
        "format_id"
      ],
      "type": "object"
    }
  ]
}
```

**Refusals:**

- `host_capability_missing`
- `no_user_activation`
- `request_pending`
- `files_format_unknown`
- `files_extension_refused`
- `save_failed`
- `dry_run_host_command`

### `hew.files.view_pdf`

- **Version:** 1
- **Tier:** Standard
- **Class:** solitary
- **Served:** host
- **Permission:** files

Hand a PDF this plugin made to the person: on the desktop Hew saves it to a private temporary file and opens it in the person's own PDF viewer; on the web Hew shows a save panel with the PDF format and the name filled in, and opens no tab. The bytes travel beside the call, never in its params, so use the SDK's hew.files.viewPdf({ bytes, name }). At most 64 MiB, and at most 256 MiB of one plugin's file and clipboard data in flight; bytes that do not start with %PDF- are refused. The name is cleaned and given the .pdf extension. Only right after the person acted in this plugin's menu item, button or window. The click counts for a few seconds, not the 5 minutes a hew.files.save_target token lasts. One save or PDF panel at a time per plugin. Any caller but a running plugin is refused host_capability_missing.

> **Preview.** Part of the preview feature Plugins (`plugins`). Only a preview build serves it; a production build leaves it out of every listing and refuses it with `preview_only`.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "name": {
      "description": "the file name for the PDF; Hew removes anything that is not a plain file name and adds .pdf",
      "minLength": 1,
      "type": "string"
    }
  },
  "required": [
    "name"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "oneOf": [
    {
      "additionalProperties": false,
      "properties": {},
      "required": [],
      "type": "object"
    },
    {
      "additionalProperties": false,
      "properties": {
        "cancelled": {
          "enum": [
            true
          ],
          "type": "boolean"
        }
      },
      "required": [
        "cancelled"
      ],
      "type": "object"
    }
  ]
}
```

**Refusals:**

- `host_capability_missing`
- `no_user_activation`
- `request_pending`
- `files_too_large`
- `files_quota_exceeded`
- `not_a_pdf`
- `save_failed`
- `dry_run_host_command`

### `hew.files.write`

- **Version:** 1
- **Tier:** Standard
- **Class:** solitary
- **Served:** host
- **Permission:** files

Write a file where the person chose with hew.files.save_target. The bytes travel beside the call, never in its params, so use the SDK's hew.files.write(token, data). At most 64 MiB a file, and at most 256 MiB of one plugin's file and clipboard data in flight. On the desktop a failed write leaves an existing file as it was. Any caller but a running plugin is refused host_capability_missing.

> **Preview.** Part of the preview feature Plugins (`plugins`). Only a preview build serves it; a production build leaves it out of every listing and refuses it with `preview_only`.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "token": {
      "description": "from hew.files.save_target",
      "minLength": 1,
      "type": "string"
    }
  },
  "required": [
    "token"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "saved": {
      "enum": [
        true
      ],
      "type": "boolean"
    }
  },
  "required": [
    "saved"
  ],
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`
- `files_token_invalid`
- `files_extension_refused`
- `files_too_large`
- `files_quota_exceeded`
- `save_failed`
- `dry_run_host_command`

## hew.geo

### `hew.geo.get`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** kernel
- **Permission:** model.read

The document's geo-reference (coordinate reference system), or null when it has none.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "geo": {
      "additionalProperties": false,
      "description": "the coordinate reference system, or null when the document has none; positions are in the system's own map unit",
      "properties": {
        "calibration_file_name": {
          "type": "string"
        },
        "description": {
          "type": "string"
        },
        "easting": {
          "description": "model origin easting, in the map unit",
          "type": "number"
        },
        "geodetic_datum": {
          "type": "string"
        },
        "height": {
          "description": "model origin height, in the map unit",
          "type": "number"
        },
        "map_projection": {
          "type": "string"
        },
        "map_unit": {
          "description": "the unit's name as the file holds it, e.g. METRE",
          "type": "string"
        },
        "map_unit_metres": {
          "description": "meters per map unit, when known",
          "exclusiveMinimum": 0,
          "type": "number"
        },
        "map_zone": {
          "type": "string"
        },
        "name": {
          "type": "string"
        },
        "northing": {
          "description": "model origin northing, in the map unit",
          "type": "number"
        },
        "scale": {
          "description": "map scale factor",
          "type": "number"
        },
        "tgl_id": {
          "type": "string"
        },
        "vertical_datum": {
          "type": "string"
        },
        "x_axis": {
          "description": "the model's x axis in the map plane, a 2D vector (not an angle)",
          "items": {
            "type": "number"
          },
          "maxItems": 2,
          "minItems": 2,
          "type": "array"
        }
      },
      "type": [
        "object",
        "null"
      ]
    }
  },
  "required": [
    "geo"
  ],
  "type": "object"
}
```

**Refusals:** none.

### `hew.geo.set`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Set the document's geo-reference to the given record, or clear it with null. One undo step.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "geo": {
      "additionalProperties": false,
      "description": "the coordinate reference system, or null when the document has none; positions are in the system's own map unit",
      "properties": {
        "calibration_file_name": {
          "type": "string"
        },
        "description": {
          "type": "string"
        },
        "easting": {
          "description": "model origin easting, in the map unit",
          "type": "number"
        },
        "geodetic_datum": {
          "type": "string"
        },
        "height": {
          "description": "model origin height, in the map unit",
          "type": "number"
        },
        "map_projection": {
          "type": "string"
        },
        "map_unit": {
          "description": "the unit's name as the file holds it, e.g. METRE",
          "type": "string"
        },
        "map_unit_metres": {
          "description": "meters per map unit, when known",
          "exclusiveMinimum": 0,
          "type": "number"
        },
        "map_zone": {
          "type": "string"
        },
        "name": {
          "type": "string"
        },
        "northing": {
          "description": "model origin northing, in the map unit",
          "type": "number"
        },
        "scale": {
          "description": "map scale factor",
          "type": "number"
        },
        "tgl_id": {
          "type": "string"
        },
        "vertical_datum": {
          "type": "string"
        },
        "x_axis": {
          "description": "the model's x axis in the map plane, a 2D vector (not an angle)",
          "items": {
            "type": "number"
          },
          "maxItems": 2,
          "minItems": 2,
          "type": "array"
        }
      },
      "type": [
        "object",
        "null"
      ]
    }
  },
  "required": [
    "geo"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `invalid_geo_reference` — That geo-location has a number that isn't finite or a unit size that isn't above zero, so it wasn't set. Fix the value and try again.

## hew.group

### `hew.group.create`

- **Version:** 1
- **Tier:** Required
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Group sibling nodes non-destructively.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "members": {
      "items": {
        "type": "string"
      },
      "type": "array"
    }
  },
  "required": [
    "members"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "group": {
      "type": "string"
    }
  },
  "required": [
    "group"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `empty_group` — Select at least one object to group.
- `duplicate_member` — The same object is in the selection twice. Reselect and try again.
- `mixed_parents` — Only siblings can be grouped — everything selected must be top-level, or all inside the same group. Move them to one level first.
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_group` — That group is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_instance` — That component instance is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.group.explode`

- **Version:** 1
- **Tier:** Required
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Dissolve a group, re-homing its members.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "id": {
      "type": "string"
    },
    "ids": {
      "description": "A list of ids, each acted on in order, all or nothing; give `id` or `ids`, not both.",
      "items": {
        "type": "string"
      },
      "minItems": 1,
      "type": "array"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `unknown_group` — That group is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.group.reparent`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Move live nodes into a group, or out to the top level, without touching their geometry.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "id": {
      "description": "The same as `ids`; give one of the two, not both.",
      "type": "string"
    },
    "ids": {
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "parent": {
      "type": [
        "string",
        "null"
      ]
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `empty_ids`
- `group_cycle` — A group can't be moved into itself or into one of its own members. Pick a different group, or move it out to the top level.
- `explode_session_scope` — That isn't available while a group or component is open for editing. Exit it first, then try again.
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_group` — That group is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_instance` — That component instance is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

## hew.guide

### `hew.guide.angular`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Add an angular construction guide.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "angle": {
      "description": "radians, right-handed about plane_normal",
      "type": "number"
    },
    "base_dir": {
      "items": {
        "type": "number"
      },
      "maxItems": 3,
      "minItems": 3,
      "type": "array"
    },
    "origin": {},
    "plane_normal": {
      "items": {
        "type": "number"
      },
      "maxItems": 3,
      "minItems": 3,
      "type": "array"
    }
  },
  "required": [
    "origin",
    "plane_normal",
    "base_dir",
    "angle"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "guide": {
      "type": "string"
    }
  },
  "required": [
    "guide"
  ],
  "type": "object"
}
```

**Refusals:**

- `degenerate_guide` — The guide needs a definite direction. Send a direction with length, or two points that are farther apart.
- `unknown_entity`
- `locator_missed`
- `ambiguous_locator`
- `no_such_point`

### `hew.guide.clear`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Delete all guides.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:** none.

### `hew.guide.line`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Add an infinite construction guide line.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "direction": {},
    "origin": {}
  },
  "required": [
    "origin",
    "direction"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "guide": {
      "type": "string"
    }
  },
  "required": [
    "guide"
  ],
  "type": "object"
}
```

**Refusals:**

- `degenerate_guide` — The guide needs a definite direction. Send a direction with length, or two points that are farther apart.
- `unknown_entity`
- `locator_missed`
- `ambiguous_locator`
- `no_such_point`

### `hew.guide.point`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Add a construction guide point.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "position": {}
  },
  "required": [
    "position"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "guide": {
      "type": "string"
    }
  },
  "required": [
    "guide"
  ],
  "type": "object"
}
```

**Refusals:**

- `degenerate_guide` — The guide needs a definite direction. Send a direction with length, or two points that are farther apart.
- `unknown_entity`
- `locator_missed`
- `ambiguous_locator`
- `no_such_point`

## hew.history

### `hew.history.redo`

- **Version:** 1
- **Tier:** Required
- **Class:** solitary
- **Served:** kernel
- **Permission:** model.write

Redo the most recently undone entry.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `nothing_to_redo` — Nothing to redo.
- `inverse_failed` — This step couldn't be undone or redone safely, so the model was left unchanged. If this keeps happening, use Report Bug to capture the session.
- `inverse_diverged` — Undo or redo produced a different result than expected, so the model was left unchanged. If this keeps happening, use Report Bug to capture the session.

### `hew.history.status`

- **Version:** 1
- **Tier:** Required
- **Class:** solitary
- **Served:** kernel
- **Permission:** model.read

History depth, the top entry's label and origin, the saved depth, and every undo/redo entry's label and origin.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "entries": {
      "properties": {
        "redo": {
          "items": {
            "properties": {
              "bookkeeping": {
                "type": "boolean"
              },
              "label": {
                "type": "string"
              },
              "origin": {}
            },
            "required": [
              "label",
              "origin",
              "bookkeeping"
            ],
            "type": "object"
          },
          "type": "array"
        },
        "undo": {
          "items": {
            "properties": {
              "bookkeeping": {
                "type": "boolean"
              },
              "label": {
                "type": "string"
              },
              "origin": {}
            },
            "required": [
              "label",
              "origin",
              "bookkeeping"
            ],
            "type": "object"
          },
          "type": "array"
        }
      },
      "required": [
        "undo",
        "redo"
      ],
      "type": "object"
    },
    "epoch": {
      "minimum": 0,
      "type": "integer"
    },
    "generation": {
      "minimum": 0,
      "type": "integer"
    },
    "redo_depth": {
      "type": "integer"
    },
    "saved_depth": {},
    "top": {},
    "undo_depth": {
      "type": "integer"
    }
  },
  "required": [
    "undo_depth",
    "redo_depth",
    "top",
    "saved_depth",
    "entries",
    "generation",
    "epoch"
  ],
  "type": "object"
}
```

**Refusals:** none.

### `hew.history.undo`

- **Version:** 1
- **Tier:** Required
- **Class:** solitary
- **Served:** kernel
- **Permission:** model.write

Undo the top history entry (optionally guarded by expected_label).

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "expected_label": {
      "type": "string"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `expected_label_mismatch`
- `nothing_to_undo` — Nothing to undo.
- `inverse_failed` — This step couldn't be undone or redone safely, so the model was left unchanged. If this keeps happening, use Report Bug to capture the session.
- `inverse_diverged` — Undo or redo produced a different result than expected, so the model was left unchanged. If this keeps happening, use Report Bug to capture the session.

## hew.i18n

### `hew.i18n.set_locale`

- **Version:** 1
- **Tier:** Standard
- **Class:** solitary
- **Served:** host
- **Permission:** always

Choose this plugin's own language, a well-formed language tag of at most 35 characters, or null to follow Hew's language again. Stored in the plugin's own storage and kept across restarts. Needs no permission. Works in Shop Mode. Any other caller is refused host_capability_missing.

> **Preview.** Part of the preview feature Plugins (`plugins`). Only a preview build serves it; a production build leaves it out of every listing and refuses it with `preview_only`.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "locale": {
      "description": "a language tag such as de or pt-BR, or null",
      "maxLength": 35,
      "type": [
        "string",
        "null"
      ]
    }
  },
  "required": [
    "locale"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`
- `dry_run_host_command`

## hew.library

### `hew.library.describe`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** host
- **Permission:** model.read

One library item's full metadata, manifest summary, and document attributes.

> **Preview values:** `"profile"` of `category`, part of the preview feature Fillet and Chamfer (`fillet`). A production build leaves them out of the schemas, refuses them with `preview_only`, and reports no item that carries one.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "item": {
      "description": "the item's id or relative path",
      "type": "string"
    }
  },
  "required": [
    "item"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "attrs": {
      "description": "the item's full document attribute dictionaries, namespace -> key -> value",
      "type": "object"
    },
    "category": {
      "enum": [
        "component",
        "material",
        "model",
        "profile"
      ],
      "type": "string"
    },
    "collection": {
      "type": "string"
    },
    "error": {
      "description": "present only when the file failed to parse",
      "type": "string"
    },
    "id": {
      "type": "string"
    },
    "keywords": {
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "mtime_ms": {
      "type": "integer"
    },
    "name": {
      "type": "string"
    },
    "path": {
      "type": "string"
    },
    "remote": {
      "description": "the remote note of an item fetched from a source (source, name, path, sha256, commit?, license?, fetchedAt, edited); absent when the item has none",
      "type": "object"
    },
    "saved_at": {
      "type": "string"
    },
    "size": {
      "type": "integer"
    },
    "summary": {
      "description": "manifest counts (objects, materials, components, ...); absent when error is present",
      "type": "object"
    }
  },
  "required": [
    "path",
    "name",
    "category",
    "keywords",
    "size",
    "mtime_ms",
    "attrs"
  ],
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`
- `unknown_library_item` — That part's Library item is no longer in the Library, so it can't be updated.

### `hew.library.insert`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** library

Insert a library item into the attached document, wired for idempotent re-insert exactly like the UI's own placement; a material item goes into the palette instead, recording no undo entry (§6.4).

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "at": {
      "description": "a translation applied to the item's world roots; identity when omitted",
      "oneOf": [
        {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        },
        {
          "type": "object"
        }
      ]
    },
    "bytes_base64": {
      "description": "the item's raw .hew bytes — exactly one of item/bytes_base64",
      "type": "string"
    },
    "content_hash": {
      "description": "sha256 hex of bytes_base64, for idempotent re-insert matching; ignored (and provenance is skipped) without it",
      "type": "string"
    },
    "item": {
      "description": "the item's id or relative path — exactly one of item/bytes_base64",
      "type": "string"
    },
    "name": {
      "type": "string"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "annotations_skipped": {
      "type": "integer"
    },
    "definitions_added": {
      "type": "integer"
    },
    "definitions_reused": {
      "type": "integer"
    },
    "guides_added": {
      "type": "integer"
    },
    "materials": {
      "description": "a material item only: its palette materials, added or reused, in item order",
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "materials_added": {
      "type": "integer"
    },
    "materials_reused": {
      "type": "integer"
    },
    "objects_added": {
      "type": "integer"
    },
    "roots": {
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "world_sketches_skipped": {
      "type": "integer"
    }
  },
  "required": [
    "roots",
    "definitions_added",
    "definitions_reused",
    "materials_added",
    "materials_reused",
    "objects_added",
    "guides_added",
    "world_sketches_skipped",
    "annotations_skipped"
  ],
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`
- `unknown_library_item` — That part's Library item is no longer in the Library, so it can't be updated.
- `load_failed` — The Library item couldn't be read, so the part wasn't updated. The Library file may be damaged.
- `component_expansion_exceeded` — That would multiply past a million rendered component parts. Reduce how many copies the nested components repeat — explode or thin out a level — and try again.
- `singular` — That transform would scale the object down to nothing, so it was refused.
- `degenerate_axis` — The rotation axis needs two distinct points. Pick a second point further from the first.
- `explode_session_scope` — That isn't available while a group or component is open for editing. Exit it first, then try again.
- `profile_not_insertable`
- `face_not_flat` — That shape is too far from the origin, or would be stretched too far, for its faces to stay flat, so it was refused. Try moving it closer to the origin, or use a smaller change.

### `hew.library.list`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** host
- **Permission:** model.read

List items in the Hew Library, optionally filtered by category, collection, or a text query.

> **Preview values:** `"profile"` of `category`, part of the preview feature Fillet and Chamfer (`fillet`). A production build leaves them out of the schemas, refuses them with `preview_only`, and reports no item that carries one.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "category": {
      "enum": [
        "component",
        "material",
        "model",
        "profile"
      ],
      "type": "string"
    },
    "collection": {
      "description": "matches this collection path and its subtree",
      "type": "string"
    },
    "query": {
      "description": "case-insensitive substring match against name and keywords",
      "type": "string"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "folder": {
      "type": "string"
    },
    "items": {
      "items": {
        "properties": {
          "category": {
            "enum": [
              "component",
              "material",
              "model",
              "profile"
            ],
            "type": "string"
          },
          "collection": {
            "type": "string"
          },
          "error": {
            "description": "present only when the file failed to parse",
            "type": "string"
          },
          "id": {
            "type": "string"
          },
          "keywords": {
            "items": {
              "type": "string"
            },
            "type": "array"
          },
          "mtime_ms": {
            "type": "integer"
          },
          "name": {
            "type": "string"
          },
          "path": {
            "type": "string"
          },
          "remote": {
            "description": "the remote note of an item fetched from a source (source, name, path, sha256, commit?, license?, fetchedAt, edited); absent when the item has none",
            "type": "object"
          },
          "saved_at": {
            "type": "string"
          },
          "size": {
            "type": "integer"
          },
          "summary": {
            "description": "manifest counts (objects, materials, components, ...); absent when error is present",
            "type": "object"
          }
        },
        "required": [
          "path",
          "name",
          "category",
          "keywords",
          "size",
          "mtime_ms"
        ],
        "type": "object"
      },
      "type": "array"
    }
  },
  "required": [
    "folder",
    "items"
  ],
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`

### `hew.library.remove`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** host
- **Permission:** library

Delete a library item.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "item": {
      "description": "the item's id or relative path",
      "type": "string"
    }
  },
  "required": [
    "item"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "removed": {
      "type": "string"
    }
  },
  "required": [
    "removed"
  ],
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`
- `unknown_library_item` — That part's Library item is no longer in the Library, so it can't be updated.

### `hew.library.save`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** kernel
- **Permission:** library

Save a selection, one material, or the whole document to the library. Records no undo entry (§6.4).

> **Preview parameters:** `profile_chain`, part of the preview feature Fillet and Chamfer (`fillet`). A production build leaves them out of the params schema and refuses them with `preview_only`.

> **Preview values:** `"profile"` of `category`, part of the preview feature Fillet and Chamfer (`fillet`). A production build leaves them out of the schemas, refuses them with `preview_only`, and reports no item that carries one.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "category": {
      "description": "defaults to component (a selection), material (a material), or model (the whole document)",
      "enum": [
        "component",
        "material",
        "model",
        "profile"
      ],
      "type": "string"
    },
    "collection": {
      "type": "string"
    },
    "keywords": {
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "material": {
      "description": "one palette material to save alone as a material item, as the palette's Save to Library does — not with selection",
      "type": "string"
    },
    "name": {
      "type": "string"
    },
    "profile_chain": {
      "description": "an open drawn chain saved as a profile item (category profile, implied): {sketch, edges: [<sketch edge id or locator>, …]}, edges in order from the profile's start on the bearing face to its end — not with selection or material",
      "properties": {
        "edges": {
          "items": {},
          "type": "array"
        },
        "sketch": {
          "type": "string"
        }
      },
      "required": [
        "sketch",
        "edges"
      ],
      "type": "object"
    },
    "replace": {
      "description": "the id or path of an existing item to overwrite in place, keeping its id",
      "type": "string"
    },
    "replace_entry": {
      "description": "for a host with no Library of its own (hew-cli --live fills it in): replace's item as hew.library.describe lists it; the item is written over as described and nothing is read from the host's Library",
      "properties": {
        "category": {
          "type": "string"
        },
        "collection": {
          "type": "string"
        },
        "id": {
          "type": "string"
        },
        "keywords": {
          "items": {
            "type": "string"
          },
          "type": "array"
        },
        "path": {
          "type": "string"
        },
        "remote": {
          "type": "object"
        }
      },
      "required": [
        "path",
        "category"
      ],
      "type": "object"
    },
    "return_bytes": {
      "description": "also return the saved item's bytes base64",
      "type": "boolean"
    },
    "selection": {
      "description": "node ids to save as a component item; omitted saves the whole document as a model item",
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "source_doc": {
      "description": "display-only \"saved from\" bookkeeping; defaults to the host's current document path when known (e.g. hew-cli --file), else omitted",
      "type": "string"
    }
  },
  "required": [
    "name"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "bytes_base64": {
      "description": "present only when return_bytes was true",
      "type": "string"
    },
    "id": {
      "type": "string"
    },
    "path": {
      "type": "string"
    }
  },
  "required": [
    "path",
    "id"
  ],
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`
- `unknown_entity`
- `empty_component` — Select at least one object to turn into a component.
- `duplicate_member` — The same object is in the selection twice. Reselect and try again.
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_group` — That group is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_instance` — That component instance is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `explode_session_scope` — That isn't available while a group or component is open for editing. Exit it first, then try again.
- `face_not_flat` — That shape is too far from the origin, or would be stretched too far, for its faces to stay flat, so it was refused. Try moving it closer to the origin, or use a smaller change.
- `save_failed`
- `unknown_library_item` — That part's Library item is no longer in the Library, so it can't be updated.
- `invalid_profile` — This profile shape isn't valid. Redraw it as one open chain.
- `locator_missed`
- `ambiguous_locator`

### `hew.library.status`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** kernel
- **Permission:** model.read

Every definition linked to a Library item, and where it stands against the item: in step, newer in the Library, changed here, changed on both sides, different, or the item missing.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "items": {
      "description": "for a host with no Library of its own (hew-cli --live fills it in): the Library items to read in place of the host's own",
      "items": {
        "additionalProperties": false,
        "properties": {
          "bytes_base64": {
            "type": "string"
          },
          "content_hash": {
            "type": "string"
          },
          "id": {
            "type": "string"
          }
        },
        "required": [
          "id",
          "bytes_base64",
          "content_hash"
        ],
        "type": "object"
      },
      "type": "array"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "links": {
      "items": {
        "properties": {
          "base": {
            "description": "the content print it had when last in step with the item; absent for a link made before 1.5",
            "type": "string"
          },
          "copies": {
            "description": "how many live placements the definition has",
            "type": "integer"
          },
          "definition": {
            "description": "the linked definition's id",
            "type": "string"
          },
          "item": {
            "description": "the Library item's id",
            "type": "string"
          },
          "locked": {
            "description": "predicts whether a lock or data from a newer Hew would make an update skip it; read from the model alone, and hew.library.update decides: for the last-copy rule it may be true for a part the update takes (its new contents, or another part of the same call, place a linked set again) or false for one it skips (a nested definition replaced in the same step, or two parts of one call that each take away a copy of the same set)",
            "type": "boolean"
          },
          "mine": {
            "description": "the definition's content print now (p1:<hex>)",
            "type": "string"
          },
          "name": {
            "description": "the definition's name, when it has one",
            "type": "string"
          },
          "state": {
            "description": "in_step: the definition holds what the item holds; library_newer: unchanged here, changed in the Library; edited_here: changed here, unchanged in the Library; both_changed: changed on both sides; different: the two differ and nothing says which side moved (a link made before 1.5, or another print scheme); item_missing: the Library no longer holds the item or the item no longer holds this definition (the part keeps working)",
            "enum": [
              "in_step",
              "library_newer",
              "edited_here",
              "both_changed",
              "different",
              "item_missing"
            ],
            "type": "string"
          },
          "theirs": {
            "description": "the item's content print of the definition now; absent when the item is missing",
            "type": "string"
          }
        },
        "required": [
          "definition",
          "item",
          "state",
          "copies",
          "locked",
          "mine"
        ],
        "type": "object"
      },
      "type": "array"
    }
  },
  "required": [
    "links"
  ],
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`

### `hew.library.update`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** library

Replace linked definitions' contents with their Library items' (Update from Library): named ones, or every one the Library has newer, as one undo entry; placements keep their poses, refused parts are skipped and named.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "all": {
      "description": "true updates every linked definition whose state is library_newer (a part also changed here is updated only when named) — exactly one of definitions/all",
      "type": "boolean"
    },
    "definitions": {
      "description": "linked definition ids to update, whatever their state — exactly one of definitions/all",
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "items": {
      "description": "for a host with no Library of its own (hew-cli --live fills it in): the Library items to read in place of the host's own",
      "items": {
        "additionalProperties": false,
        "properties": {
          "bytes_base64": {
            "type": "string"
          },
          "content_hash": {
            "type": "string"
          },
          "id": {
            "type": "string"
          }
        },
        "required": [
          "id",
          "bytes_base64",
          "content_hash"
        ],
        "type": "object"
      },
      "type": "array"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "also_updated": {
      "description": "nested definitions from the same item replaced in the same step",
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "definitions_added": {
      "description": "definitions the items carried that the model did not hold, copied in",
      "type": "integer"
    },
    "kept": {
      "description": "definitions from the same item as a nested part of an updated one, left exactly as they were because they were changed here or a lock holds them; the updated part got a fresh copy of the item's definition instead",
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "materials_added": {
      "type": "integer"
    },
    "skipped": {
      "items": {
        "properties": {
          "definition": {
            "type": "string"
          },
          "detail": {
            "description": "the refusal's detail; for locked_node, node is the locked node (inside the part, or the copy that locks it)",
            "type": "object"
          },
          "explanation": {
            "type": "string"
          },
          "name": {
            "type": "string"
          },
          "refusal": {
            "description": "why it was left as it was, a refusal name: locked_node, explode_session_scope, component_cycle, component_depth_exceeded, component_expansion_exceeded, unknown_library_item, load_failed, unknown_component",
            "type": "string"
          }
        },
        "required": [
          "definition",
          "refusal",
          "explanation",
          "detail"
        ],
        "type": "object"
      },
      "type": "array"
    },
    "unchanged": {
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "updated": {
      "description": "requested definitions whose contents were replaced",
      "items": {
        "type": "string"
      },
      "type": "array"
    }
  },
  "required": [
    "updated",
    "also_updated",
    "unchanged",
    "kept",
    "skipped",
    "definitions_added",
    "materials_added"
  ],
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`
- `unknown_entity`
- `unknown_library_item` — That part's Library item is no longer in the Library, so it can't be updated.
- `load_failed` — The Library item couldn't be read, so the part wasn't updated. The Library file may be damaged.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.
- `explode_session_scope` — That isn't available while a group or component is open for editing. Exit it first, then try again.
- `component_cycle` — Placing that instance here would make a component contain itself, directly or through another component. Pick a different definition, or explode/make unique the instance that closes the loop.
- `component_depth_exceeded` — That would nest components deeper than Hew supports. Flatten one of the levels — explode an instance, or make it unique — before placing this one.
- `component_expansion_exceeded` — That would multiply past a million rendered component parts. Reduce how many copies the nested components repeat — explode or thin out a level — and try again.
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.

### `hew.library.update_meta`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** host
- **Permission:** library

Edit a library item's name, keywords, or collection in place.

> **Preview values:** `"profile"` of `category`, part of the preview feature Fillet and Chamfer (`fillet`). A production build leaves them out of the schemas, refuses them with `preview_only`, and reports no item that carries one.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "collection": {
      "type": "string"
    },
    "item": {
      "description": "the item's id or relative path",
      "type": "string"
    },
    "keywords": {
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "name": {
      "type": "string"
    }
  },
  "required": [
    "item"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "category": {
      "enum": [
        "component",
        "material",
        "model",
        "profile"
      ],
      "type": "string"
    },
    "collection": {
      "type": "string"
    },
    "id": {
      "type": "string"
    },
    "keywords": {
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "name": {
      "type": "string"
    },
    "remote": {
      "description": "the remote note of an item fetched from a source (source, name, path, sha256, commit?, license?, fetchedAt, edited); absent when the item has none",
      "type": "object"
    },
    "saved_at": {
      "type": "string"
    }
  },
  "required": [
    "name",
    "category",
    "keywords"
  ],
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`
- `unknown_library_item` — That part's Library item is no longer in the Library, so it can't be updated.
- `save_failed`

## hew.material

### `hew.material.create`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Add a color or texture material to the palette. Registry-state: records no undo entry (§6.4).

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "color": {
      "description": "required without a texture; with one it tints the image (default white: the image as-is)",
      "items": {
        "maximum": 255,
        "minimum": 0,
        "type": "integer"
      },
      "maxItems": 4,
      "minItems": 3,
      "type": "array"
    },
    "name": {
      "type": "string"
    },
    "texture": {
      "additionalProperties": false,
      "description": "an image texture: a PNG or JPEG, inline or a file path (hew-cli reads it), and the meters one tile covers",
      "properties": {
        "bytes_base64": {
          "description": "the encoded PNG/JPEG — exactly one of bytes_base64/path",
          "type": "string"
        },
        "path": {
          "description": "an image file, read by hew-cli — exactly one of bytes_base64/path",
          "type": "string"
        },
        "world_size": {
          "description": "[width, height] in meters of one tile",
          "items": {
            "exclusiveMinimum": 0,
            "type": "number"
          },
          "maxItems": 2,
          "minItems": 2,
          "type": "array"
        }
      },
      "required": [
        "world_size"
      ],
      "type": "object"
    }
  },
  "required": [
    "name"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "material": {
      "type": "string"
    }
  },
  "required": [
    "material"
  ],
  "type": "object"
}
```

**Refusals:**

- `load_failed` — The Library item couldn't be read, so the part wasn't updated. The Library file may be damaged.
- `host_capability_missing`

### `hew.material.paint`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Paint a face (by default its whole logical face: a fillet, a cylinder wall; `logical: false` paints one facet) or an entity.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "face": {
      "description": "a face locator {object | path, at} | {object | path, ray} | {\"$face\"}; through a path the definition's face is painted, so every copy shows it"
    },
    "id": {
      "description": "an object (its base material), an instance (the placement's own material), or a definition (every object it owns)",
      "type": "string"
    },
    "ids": {
      "description": "A list of ids, each acted on in order, all or nothing; give `id` or `ids`, not both.",
      "items": {
        "description": "an object (its base material), an instance (the placement's own material), or a definition (every object it owns)",
        "type": "string"
      },
      "minItems": 1,
      "type": "array"
    },
    "logical": {
      "type": "boolean"
    },
    "material": {
      "description": "required: a material id, or null to remove the paint",
      "type": [
        "string",
        "null"
      ]
    },
    "scope": {
      "description": "for an instance id: the placement (default) or its definition; a definition id takes only \"definition\"",
      "enum": [
        "instance",
        "definition"
      ],
      "type": "string"
    }
  },
  "required": [
    "material"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_instance` — That component instance is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_face` — That face is no longer there. The model changed since it was read. Query the object's faces again and pick a current one.
- `unknown_material` — That material is no longer in the palette. Pick another swatch.
- `locator_missed`
- `ambiguous_locator`
- `face_token_unknown`
- `face_token_stale`
- `unknown_occurrence`
- `not_an_object`
- `explode_session_scope` — That isn't available while a group or component is open for editing. Exit it first, then try again.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.material.position_texture`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Position a face's texture by three tile-corner pins, or reset it to the default projection.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "face": {
      "description": "a face locator (§5.2)"
    },
    "pins": {
      "additionalProperties": false,
      "description": "three corners of one texture tile, in the face's object frame (as a locator's `at`), projected onto the face: origin, one tile along the width (u), one tile along the height (v) — exactly one of pins/reset",
      "properties": {
        "origin": {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        },
        "u": {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        },
        "v": {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        }
      },
      "required": [
        "origin",
        "u",
        "v"
      ],
      "type": "object"
    },
    "reset": {
      "description": "true: back to the default projection at the material's tile size — exactly one of pins/reset",
      "type": "boolean"
    }
  },
  "required": [
    "face"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_face` — That face is no longer there. The model changed since it was read. Query the object's faces again and pick a current one.
- `locator_missed`
- `ambiguous_locator`
- `face_token_unknown`
- `face_token_stale`
- `degenerate_pins`
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.material.replace`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Replace one material with another everywhere it is painted, or within one object.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "from": {
      "description": "the material to replace; null: unpainted object bases",
      "type": [
        "string",
        "null"
      ]
    },
    "id": {
      "description": "The same as `object`; give one of the two, not both.",
      "type": "string"
    },
    "object": {
      "description": "only within this object; omitted: the whole document, instance materials included",
      "type": "string"
    },
    "to": {
      "description": "the material it becomes; null: unpaint",
      "type": [
        "string",
        "null"
      ]
    }
  },
  "required": [
    "from",
    "to"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.material.set_default`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Set an object's default material.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "id": {
      "type": "string"
    },
    "ids": {
      "description": "A list of ids, each acted on in order, all or nothing; give `id` or `ids`, not both.",
      "items": {
        "type": "string"
      },
      "minItems": 1,
      "type": "array"
    },
    "material": {
      "description": "required: a material id, or null to remove the paint",
      "type": [
        "string",
        "null"
      ]
    }
  },
  "required": [
    "material"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_material` — That material is no longer in the palette. Pick another swatch.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.material.set_opacity`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Set a material's opacity.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "alpha": {
      "maximum": 255,
      "minimum": 0,
      "type": "integer"
    },
    "material": {
      "type": "string"
    }
  },
  "required": [
    "material",
    "alpha"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `unknown_material` — That material is no longer in the palette. Pick another swatch.

### `hew.material.set_pbr`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Set a material's metallic and roughness factors (0 to 1); its maps and strengths are kept.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "material": {
      "type": "string"
    },
    "metallic": {
      "description": "0 dielectric to 1 metal",
      "maximum": 1,
      "minimum": 0,
      "type": "number"
    },
    "roughness": {
      "description": "0 mirror to 1 fully diffuse",
      "maximum": 1,
      "minimum": 0,
      "type": "number"
    }
  },
  "required": [
    "material",
    "metallic",
    "roughness"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `unknown_material` — That material is no longer in the palette. Pick another swatch.

## hew.meta

### `hew.meta.capabilities`

- **Version:** 1
- **Tier:** Required
- **Class:** read-only
- **Served:** kernel
- **Permission:** always

The registry as data: every granted command's schemas, summary, and refusal inventory.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "commands": {
      "items": {
        "properties": {
          "class": {
            "enum": [
              "model_mutating",
              "read_only",
              "solitary"
            ],
            "type": "string"
          },
          "implemented": {
            "type": "boolean"
          },
          "name": {
            "type": "string"
          },
          "params": {
            "type": "object"
          },
          "refusals": {
            "items": {
              "type": "string"
            },
            "type": "array"
          },
          "result": {
            "type": "object"
          },
          "summary": {
            "type": "string"
          },
          "version": {
            "type": "integer"
          }
        },
        "required": [
          "name",
          "version",
          "summary",
          "class",
          "params",
          "result",
          "refusals",
          "implemented"
        ],
        "type": "object"
      },
      "type": "array"
    }
  },
  "required": [
    "commands"
  ],
  "type": "object"
}
```

**Refusals:** none.

### `hew.meta.documents`

- **Version:** 1
- **Tier:** Required
- **Class:** read-only
- **Served:** host
- **Permission:** model.read

The host's open documents: id, title, path, dirty, and — in the desktop app — label, front, and attached.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "documents": {
      "items": {
        "properties": {
          "attached": {
            "description": "this is the connection's current document",
            "type": "boolean"
          },
          "dirty": {
            "type": "boolean"
          },
          "document_id": {
            "description": "the persistent UUID the document's file carries (lowercase, hyphenated); null until the document is first saved",
            "type": [
              "string",
              "null"
            ]
          },
          "front": {
            "description": "this is the user's front-most document window",
            "type": "boolean"
          },
          "id": {
            "description": "doc_N, unique for the host's lifetime and never reused",
            "type": "string"
          },
          "label": {
            "description": "the client-chosen label given at hew.doc.new/open, if any",
            "type": "string"
          },
          "path": {
            "description": "the file last opened from or saved to; null while unsaved",
            "type": [
              "string",
              "null"
            ]
          },
          "title": {
            "type": "string"
          }
        },
        "required": [
          "id",
          "title",
          "path",
          "dirty",
          "document_id"
        ],
        "type": "object"
      },
      "type": "array"
    }
  },
  "required": [
    "documents"
  ],
  "type": "object"
}
```

**Refusals:**

- `dry_run_host_command`

### `hew.meta.hello`

- **Version:** 1
- **Tier:** Required
- **Class:** read-only
- **Served:** kernel
- **Permission:** always

Open the connection: negotiate protocol and encoding, learn the granted profile and open documents.

**Params schema:**

```json
{
  "properties": {
    "client": {
      "properties": {
        "name": {
          "type": "string"
        },
        "version": {
          "type": "string"
        }
      },
      "type": "object"
    },
    "encodings": {
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "protocol": {
      "type": "integer"
    },
    "token": {
      "type": "string"
    }
  },
  "required": [
    "protocol"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "app": {
      "properties": {
        "name": {
          "type": "string"
        },
        "version": {
          "type": "string"
        }
      },
      "required": [
        "name",
        "version"
      ],
      "type": "object"
    },
    "documents": {
      "items": {
        "properties": {
          "attached": {
            "description": "this is the connection's current document",
            "type": "boolean"
          },
          "dirty": {
            "type": "boolean"
          },
          "document_id": {
            "description": "the persistent UUID the document's file carries (lowercase, hyphenated); null until the document is first saved",
            "type": [
              "string",
              "null"
            ]
          },
          "front": {
            "description": "this is the user's front-most document window",
            "type": "boolean"
          },
          "id": {
            "description": "doc_N, unique for the host's lifetime and never reused",
            "type": "string"
          },
          "label": {
            "description": "the client-chosen label given at hew.doc.new/open, if any",
            "type": "string"
          },
          "path": {
            "description": "the file last opened from or saved to; null while unsaved",
            "type": [
              "string",
              "null"
            ]
          },
          "title": {
            "type": "string"
          }
        },
        "required": [
          "id",
          "title",
          "path",
          "dirty",
          "document_id"
        ],
        "type": "object"
      },
      "type": "array"
    },
    "encoding": {
      "type": "string"
    },
    "grant": {
      "type": "object"
    },
    "profile": {
      "enum": [
        "core",
        "app",
        "plugin"
      ],
      "type": "string"
    },
    "protocol": {
      "type": "integer"
    }
  },
  "required": [
    "protocol",
    "app",
    "profile",
    "encoding",
    "documents"
  ],
  "type": "object"
}
```

**Refusals:** none.

## hew.object

### `hew.object.crease`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Set or clear the crease on edges, which keeps them sharp under Smooth.

> **Preview.** Part of the preview feature Smooth (`smooth`). Only a preview build serves it; a production build leaves it out of every listing and refuses it with `preview_only`.

**Params schema:**

```json
{
  "properties": {
    "crease": {
      "default": true,
      "type": "boolean"
    },
    "edges": {
      "items": {
        "description": "an edge locator {object, at}; all on one object",
        "type": "object"
      },
      "minItems": 1,
      "type": "array"
    },
    "propagate": {
      "default": "none",
      "description": "tangent: also follow each edge's tangent continuations",
      "enum": [
        "none",
        "tangent"
      ]
    }
  },
  "required": [
    "edges"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "edges": {
      "description": "how many kernel edges changed",
      "type": "integer"
    }
  },
  "required": [
    "edges"
  ],
  "type": "object"
}
```

**Refusals:**

- `crease_on_soft_edge` — Soft seams can't be creased.
- `crease_on_boundary` — An edge on an opening can't be creased.
- `edges_span_objects`
- `shape_degenerate` — That change didn't produce a valid solid. The model is unchanged.
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_entity`
- `locator_missed`
- `ambiguous_locator`
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.object.smooth`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Set an object's Smooth level (0 = Off, 1–3): its faces become the cage of a subdivision surface.

> **Preview.** Part of the preview feature Smooth (`smooth`). Only a preview build serves it; a production build leaves it out of every listing and refuses it with `preview_only`.

**Params schema:**

```json
{
  "properties": {
    "id": {
      "description": "The same as `object`; give one of the two, not both.",
      "type": "string"
    },
    "level": {
      "description": "0 = Off",
      "maximum": 3,
      "minimum": 0,
      "type": "integer"
    },
    "object": {
      "description": "an object id",
      "type": "string"
    }
  },
  "required": [
    "level"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "type": "object"
}
```

**Refusals:**

- `amount_out_of_range` — That amount is out of range.
- `smooth_too_dense` — This shape is too dense for that Smooth level. Try a lower level, or simplify the shape first.
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_entity`
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

## hew.permissions

### `hew.permissions.request`

- **Version:** 1
- **Tier:** Standard
- **Class:** solitary
- **Served:** host
- **Permission:** always

Ask the person using Hew to grant this plugin some of the optional permissions its manifest declares (optionalPermissions). Only a plugin can ask, from its own connection, and only right after the person used one of that plugin's actions or acted in one of its windows; Hew shows what the plugin would be able to do and the person decides. Names the plugin already holds are granted without asking. The grant applies at once to the running plugin, which receives a grant message and keeps running. After a no, the same plugin is refused for a minute. Not available in Shop Mode. Any other caller is refused host_capability_missing.

> **Preview.** Part of the preview feature Plugins (`plugins`). Only a preview build serves it; a production build leaves it out of every listing and refuses it with `preview_only`.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "permissions": {
      "description": "names from the manifest's optionalPermissions",
      "items": {
        "maxLength": 256,
        "minLength": 1,
        "type": "string"
      },
      "maxItems": 64,
      "minItems": 1,
      "type": "array"
    },
    "reason": {
      "description": "shown to the person; plain text",
      "maxLength": 200,
      "type": "string"
    }
  },
  "required": [
    "permissions"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "granted": {
      "description": "the names asked for that the plugin now holds",
      "items": {
        "type": "string"
      },
      "type": "array"
    }
  },
  "required": [
    "granted"
  ],
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`
- `permission_not_requestable`
- `no_user_activation`
- `request_pending`
- `request_declined`
- `not_available_in_shop`

## hew.plugin

### `hew.plugin.activity`

- **Version:** 1
- **Tier:** Standard
- **Class:** solitary
- **Served:** host
- **Permission:** first_party

What a plugin did in the app, newest first, at most 500 entries: each state a window reported for it (enabled, activating, activated, crashed, blocked, idle, unloaded), when, in which window, and why. Reads only; the log is kept by the app and goes with the plugin when it is uninstalled.

> **Preview.** Part of the preview feature Plugins (`plugins`). Only a preview build serves it; a production build leaves it out of every listing and refuses it with `preview_only`.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "id": {
      "description": "an installed plugin's id",
      "maxLength": 128,
      "minLength": 1,
      "type": "string"
    }
  },
  "required": [
    "id"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "entries": {
      "items": {
        "properties": {
          "at": {
            "description": "milliseconds since the Unix epoch",
            "type": "integer"
          },
          "reason": {
            "description": "cleaned, at most 160 characters",
            "type": [
              "string",
              "null"
            ]
          },
          "state": {
            "enum": [
              "enabled",
              "activating",
              "activated",
              "crashed",
              "blocked",
              "idle",
              "unloaded"
            ],
            "type": "string"
          },
          "window": {
            "description": "the label of the window that reported it",
            "type": "string"
          }
        },
        "required": [
          "at",
          "window",
          "state",
          "reason"
        ],
        "type": "object"
      },
      "type": "array"
    }
  },
  "required": [
    "entries"
  ],
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`
- `plugins_disabled`
- `no_plugin_dir`
- `invalid_params`
- `not_installed`
- `installed_unreadable`
- `storage_unreadable`
- `dry_run_host_command`
- `io`

### `hew.plugin.console`

- **Version:** 1
- **Tier:** Standard
- **Class:** solitary
- **Served:** host
- **Permission:** first_party

What a plugin logged to the app's console, newest first: each line's time, level (log, info, warn, error) and text, at most `limit` lines (default 200, at most 500). Reads only; the lines are kept by the app and go with the plugin when it is uninstalled.

> **Preview.** Part of the preview feature Plugins (`plugins`). Only a preview build serves it; a production build leaves it out of every listing and refuses it with `preview_only`.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "id": {
      "description": "an installed plugin's id",
      "maxLength": 128,
      "minLength": 1,
      "type": "string"
    },
    "limit": {
      "default": 200,
      "description": "how many lines to read, newest first",
      "maximum": 500,
      "minimum": 1,
      "type": "integer"
    }
  },
  "required": [
    "id"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "lines": {
      "items": {
        "properties": {
          "at": {
            "description": "milliseconds since the Unix epoch",
            "type": "integer"
          },
          "level": {
            "enum": [
              "log",
              "info",
              "warn",
              "error"
            ],
            "type": "string"
          },
          "text": {
            "description": "cleaned, at most 2000 characters",
            "type": "string"
          }
        },
        "required": [
          "at",
          "level",
          "text"
        ],
        "type": "object"
      },
      "type": "array"
    }
  },
  "required": [
    "lines"
  ],
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`
- `plugins_disabled`
- `no_plugin_dir`
- `invalid_params`
- `not_installed`
- `installed_unreadable`
- `storage_unreadable`
- `dry_run_host_command`
- `io`

### `hew.plugin.dev`

- **Version:** 1
- **Tier:** Standard
- **Class:** solitary
- **Served:** host
- **Permission:** first_party

Ask the app to show the person a request to load a plugin from a folder. Nothing is loaded, staged or read: the person picks the folder in the app's own folder picker, which opens at `path`, and reads what the plugin asks for before anything runs. The answer only says the request is waiting. Refused while developer mode is off, while another request waits, and for a while after the person dismisses one.

> **Preview.** Part of the preview feature Plugins (`plugins`). Only a preview build serves it; a production build leaves it out of every listing and refuses it with `preview_only`.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "path": {
      "description": "the plugin's folder; shown to the person and used as a starting point for the picker, never read",
      "minLength": 1,
      "type": "string"
    }
  },
  "required": [
    "path"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "status": {
      "enum": [
        "awaiting_user"
      ],
      "type": "string"
    }
  },
  "required": [
    "status"
  ],
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`
- `plugins_disabled`
- `no_plugin_dir`
- `plugins_off`
- `developer_mode_off`
- `confirmation_open`
- `request_waiting`
- `request_dismissed`
- `dry_run_host_command`
- `io`

### `hew.plugin.list`

- **Version:** 1
- **Tier:** Standard
- **Class:** solitary
- **Served:** host
- **Permission:** first_party

List the plugins installed in the app: id, display name, version, where each came from (file, dir, index, git or url), whether it is turned on, and its state. A folder plugin is needs_developer_mode while developer mode is off, needs_review while the person has not yet read a change to what it asks for, checking until its folder has been compared since it started being watched (nothing of it is read before), plugins_off for the same while no window runs a plugin host (nothing will compare it), unreadable when its record cannot be read, and blocked when the plugin list has blocked it. The list says whether a request to load a folder (hew.plugin.dev) is still waiting for the person, including while they are reading what the plugin asks for, and carries no folder path and does not say whether a plugin is running. Reads only.

> **Preview.** Part of the preview feature Plugins (`plugins`). Only a preview build serves it; a production build leaves it out of every listing and refuses it with `preview_only`.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "developer_mode": {
      "type": "boolean"
    },
    "plugins": {
      "items": {
        "properties": {
          "enabled": {
            "type": "boolean"
          },
          "id": {
            "type": "string"
          },
          "name": {
            "type": "string"
          },
          "source": {
            "description": "null when the record is unreadable",
            "enum": [
              "file",
              "dir",
              "index",
              "git",
              "url",
              null
            ],
            "type": [
              "string",
              "null"
            ]
          },
          "state": {
            "enum": [
              "installed",
              "needs_developer_mode",
              "needs_review",
              "checking",
              "plugins_off",
              "unreadable",
              "blocked"
            ],
            "type": "string"
          },
          "version": {
            "description": "null when the record is unreadable",
            "type": [
              "string",
              "null"
            ]
          }
        },
        "required": [
          "id",
          "name",
          "version",
          "source",
          "enabled",
          "state"
        ],
        "type": "object"
      },
      "type": "array"
    },
    "request_waiting": {
      "description": "true while a request to load a plugin is waiting for the person, including while they are reading what the plugin asks for; no path, no id",
      "type": "boolean"
    }
  },
  "required": [
    "plugins",
    "developer_mode",
    "request_waiting"
  ],
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`
- `plugins_disabled`
- `no_plugin_dir`
- `dry_run_host_command`

### `hew.plugin.reload`

- **Version:** 1
- **Tier:** Standard
- **Class:** solitary
- **Served:** host
- **Permission:** first_party

Ask every window running plugins to reload a plugin loaded from a developer folder, as when its files change: its running copy stops and starts again from the folder. Only while developer mode is on, never for a plugin installed from a package, one waiting for the person to review a change, or one that stopped (that one starts again only when the person turns it off and on). At most once every two seconds per plugin. The answer only says the reload was asked for.

> **Preview.** Part of the preview feature Plugins (`plugins`). Only a preview build serves it; a production build leaves it out of every listing and refuses it with `preview_only`.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "id": {
      "description": "an installed plugin's id",
      "maxLength": 128,
      "minLength": 1,
      "type": "string"
    }
  },
  "required": [
    "id"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "status": {
      "enum": [
        "reloading"
      ],
      "type": "string"
    }
  },
  "required": [
    "status"
  ],
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`
- `plugins_disabled`
- `no_plugin_dir`
- `invalid_params`
- `plugins_off`
- `developer_mode_off`
- `not_installed`
- `installed_unreadable`
- `not_a_developer_folder`
- `plugin_blocked`
- `plugin_stopped`
- `plugin_turned_off`
- `reload_too_soon`
- `dry_run_host_command`
- `storage_unreadable`
- `io`

## hew.print

### `hew.print.pdf`

- **Version:** 1
- **Tier:** Standard
- **Class:** solitary
- **Served:** host
- **Permission:** model.read

Print the document to a PDF the way Save PDF in File ▸ Print… does: standard (one page, the view as-is) or scaled (parallel projection at an exact drawing scale, tiled across as many pages as the drawing needs (up to 1000; beyond that print_too_many_pages) with overlap bands, crop/trim marks, a scale bar, and a title block). Line art is vector (hidden lines removed); shaded is a software-rasterized bitmap per page. Bytes base64 inline, or written to path. Text the bundled fonts do not cover (Japanese, Hebrew, Chinese, Korean or Thai, and some symbols) is drawn as empty boxes and named under warnings. Dimensions and leader texts are not printed; warnings names them too.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "camera": {
      "description": "as hew.view.snapshot; scaled prints use its direction with parallel projection",
      "type": "object"
    },
    "include_hidden": {
      "description": "line art: dashed hidden lines",
      "type": "boolean"
    },
    "margin_mm": {
      "description": "defaults to 12.7 (½ in)",
      "type": "number"
    },
    "marks": {
      "description": "crop/trim marks and neighbour labels; defaults to true",
      "type": "boolean"
    },
    "mode": {
      "description": "defaults to scaled",
      "enum": [
        "scaled",
        "standard"
      ],
      "type": "string"
    },
    "orientation": {
      "description": "defaults to auto (fewer tiles; standard follows the view's aspect)",
      "enum": [
        "auto",
        "portrait",
        "landscape"
      ],
      "type": "string"
    },
    "overlap_mm": {
      "description": "tile overlap band, defaults to 10; 0 for none",
      "type": "number"
    },
    "paper": {
      "description": "\"letter\" | \"legal\" | \"tabloid\" | \"a5\" | \"a4\" | \"a3\" (default a4) or {w_mm, h_mm}",
      "oneOf": [
        {
          "type": "string"
        },
        {
          "properties": {
            "h_mm": {
              "type": "number"
            },
            "w_mm": {
              "type": "number"
            }
          },
          "required": [
            "w_mm",
            "h_mm"
          ],
          "type": "object"
        }
      ]
    },
    "path": {
      "description": "write the PDF here instead of returning it inline",
      "type": "string"
    },
    "scale": {
      "description": "scaled: paper/model, defaults to 0.1 (1:10)",
      "type": "number"
    },
    "scale_bar": {
      "description": "defaults to true",
      "type": "boolean"
    },
    "scale_label": {
      "description": "title-block scale text; defaults to the ratio (\"1:10\")",
      "type": "string"
    },
    "scene": {
      "type": "string"
    },
    "style": {
      "description": "defaults to line_art (vector)",
      "enum": [
        "line_art",
        "shaded"
      ],
      "type": "string"
    },
    "title": {
      "description": "title-block document name; defaults to the document's",
      "type": "string"
    },
    "title_block": {
      "description": "defaults to true",
      "type": "boolean"
    },
    "units": {
      "description": "scale-bar family, defaults to metric",
      "enum": [
        "metric",
        "imperial"
      ],
      "type": "string"
    },
    "view": {
      "enum": [
        "iso",
        "front",
        "back",
        "left",
        "right",
        "top",
        "bottom"
      ],
      "type": "string"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "cols": {
      "type": "integer"
    },
    "pages": {
      "type": "integer"
    },
    "path": {
      "type": "string"
    },
    "pdf_base64": {
      "description": "present only when path was not given",
      "type": "string"
    },
    "rows": {
      "type": "integer"
    },
    "warnings": {
      "description": "present only when the PDF does not say everything right. pdf_text_not_drawn: the strings have a character the bundled fonts do not cover (Japanese, Hebrew, Chinese, Korean or Thai text, and some symbols), so the PDF shows empty boxes for them. pdf_annotations_not_drawn: the strings name the dimensions and leader texts left off the pages. pdf_dpi_reduced: the sheet is too large to draw shaded pages at 300 dpi, and the string is the dpi used. pdf_textures_not_drawn: the strings name the materials whose texture image cannot be read, so the shaded pages show their plain color. pdf_line_art_bitmap: the model is too complex for vector line work, so line art prints as shaded bitmap pages instead, and the strings say whether drawn lines are left out of the bitmap.",
      "items": {
        "properties": {
          "code": {
            "enum": [
              "pdf_text_not_drawn",
              "pdf_annotations_not_drawn",
              "pdf_dpi_reduced",
              "pdf_textures_not_drawn",
              "pdf_line_art_bitmap"
            ],
            "type": "string"
          },
          "strings": {
            "items": {
              "type": "string"
            },
            "type": "array pdf_line_art_bitmap: the model is too complex for vector line work, so line art prints as shaded bitmap pages instead, and the strings say whether drawn lines are left out of the bitmap."
          }
        },
        "required": [
          "code",
          "strings"
        ],
        "type": "object"
      },
      "type": "array"
    }
  },
  "required": [
    "pages",
    "cols",
    "rows"
  ],
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`
- `nothing_to_render`
- `print_too_many_pages`
- `save_failed`
- `unknown_scene` — That Scene no longer exists — it may have been deleted.

## hew.query

### `hew.query.changes_since`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** kernel
- **Permission:** model.read

What changed since a history generation: the union of the change sets since then, or `full` when the history no longer reaches back that far.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "generation": {
      "minimum": 0,
      "type": "integer"
    }
  },
  "required": [
    "generation"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "changes": {
      "additionalProperties": false,
      "properties": {
        "added": {
          "items": {
            "type": "string"
          },
          "type": "array"
        },
        "attrs": {
          "items": {
            "additionalProperties": false,
            "properties": {
              "id": {
                "type": "string"
              },
              "ns": {
                "type": "string"
              },
              "scope": {
                "enum": [
                  "entity",
                  "face",
                  "edge"
                ]
              }
            },
            "required": [
              "id",
              "ns",
              "scope"
            ],
            "type": "object"
          },
          "type": "array"
        },
        "copied_from": {
          "description": "[new, source] pairs of public ids for entities copied in the range",
          "items": {
            "items": {
              "type": "string"
            },
            "maxItems": 2,
            "minItems": 2,
            "type": "array"
          },
          "type": "array"
        },
        "document": {
          "type": "boolean"
        },
        "full": {
          "type": "boolean"
        },
        "linked": {
          "description": "linked-copy wraps made in the range: the source, the placement that now stands for it, and the shared definition",
          "items": {
            "additionalProperties": false,
            "properties": {
              "definition": {
                "type": "string"
              },
              "instance": {
                "type": "string"
              },
              "source": {
                "type": "string"
              }
            },
            "required": [
              "source",
              "instance",
              "definition"
            ],
            "type": "object"
          },
          "type": "array"
        },
        "modified": {
          "items": {
            "type": "string"
          },
          "type": "array"
        },
        "removed": {
          "items": {
            "type": "string"
          },
          "type": "array"
        }
      },
      "required": [
        "added",
        "removed",
        "modified",
        "attrs",
        "document",
        "full",
        "linked",
        "copied_from"
      ],
      "type": "object"
    },
    "epoch": {
      "type": "integer"
    },
    "from": {
      "type": "integer"
    },
    "generation": {
      "type": "integer"
    }
  },
  "required": [
    "generation",
    "epoch",
    "from",
    "changes"
  ],
  "type": "object"
}
```

**Refusals:** none.

### `hew.query.context`

- **Version:** 1
- **Tier:** Required
- **Class:** read-only
- **Served:** kernel
- **Permission:** model.read

The open editing-context frame stack, with the app's fallback entries and whether a gesture is armed.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "armed": {
      "description": "a tool gesture is armed in the user's window; false headless",
      "type": "boolean"
    },
    "direct_members": {},
    "epoch": {
      "minimum": 0,
      "type": "integer"
    },
    "fallback": {
      "description": "the app's in-context entries inside the innermost open frame, outermost first; empty headless",
      "items": {
        "additionalProperties": false,
        "properties": {
          "id": {
            "type": "string"
          },
          "kind": {
            "enum": [
              "object",
              "instance"
            ],
            "type": "string"
          }
        },
        "required": [
          "kind",
          "id"
        ],
        "type": "object"
      },
      "type": "array"
    },
    "generation": {
      "minimum": 0,
      "type": "integer"
    },
    "stack": {
      "type": "array"
    }
  },
  "required": [
    "stack",
    "fallback",
    "armed",
    "generation",
    "epoch"
  ],
  "type": "object"
}
```

**Refusals:** none.

### `hew.query.entity`

- **Version:** 1
- **Tier:** Required
- **Class:** read-only
- **Served:** kernel
- **Permission:** model.read

One entity's details.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "id": {
      "description": "any public id, including a sketch's own edge id (\"edg_…\", HEW_API.md §5.2) — a sketch's `hew.query.scene`/`hew.query.entity` listing hands these out, and this command answers them directly with `{kind:\"edge\", sketch, from, to, length, curve}`",
      "type": "string"
    }
  },
  "required": [
    "id"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "epoch": {
      "minimum": 0,
      "type": "integer"
    },
    "frozen": {
      "description": "objects, groups, and instances: whether a lock keeps it from changing — its own, a locked group above it, or a locked shape it is part of — or data from a newer Hew does (see newer). Edits to a frozen entity refuse locked_node, or newer_node when newer data freezes it",
      "type": "boolean"
    },
    "generation": {
      "minimum": 0,
      "type": "integer"
    },
    "id": {
      "type": "string"
    },
    "kind": {
      "type": "string"
    },
    "locked": {
      "description": "objects, groups, instances, and components: locked itself (an instance by its component's lock, shared by every copy)",
      "type": "boolean"
    },
    "newer": {
      "additionalProperties": false,
      "description": "present only when the node's row holds data from a newer Hew than this build understands, which a save keeps while the node is untouched. A node frozen only by this has frozen true and locked false",
      "properties": {
        "approx": {
          "description": "this build draws the node approximately",
          "type": "boolean"
        },
        "readonly": {
          "description": "the data makes the node read-only in this build: a node is frozen, a component's contents are (its placements are not)",
          "type": "boolean"
        },
        "since": {
          "description": "the highest release among the features whose data it holds (major.minor.patch); null when none of the data names a feature",
          "type": [
            "string",
            "null"
          ]
        }
      },
      "required": [
        "since",
        "readonly",
        "approx"
      ],
      "type": "object"
    }
  },
  "required": [
    "kind",
    "id",
    "generation",
    "epoch"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`

### `hew.query.faces`

- **Version:** 1
- **Tier:** Required
- **Class:** read-only
- **Served:** kernel
- **Permission:** model.read

A solid's faces: planes, areas, centroids, boundary loops.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "id": {
      "description": "The same as `object`; give one of the two, not both.",
      "type": "string"
    },
    "object": {
      "description": "an object id; give this or path",
      "type": "string"
    },
    "path": {
      "description": "an occurrence path ending at an object ([...instances, object]); each face then also reports material_effective through it",
      "items": {
        "type": "string"
      },
      "minItems": 1,
      "type": "array"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "epoch": {
      "minimum": 0,
      "type": "integer"
    },
    "faces": {
      "description": "per face: object, plane, area, centroid, outer, holes, material, surface, texture_pins, attrs (the face's attribute dictionary, namespace -> key -> value, {} for none), and material_effective when asked through a path",
      "items": {
        "properties": {
          "blend": {
            "description": "present on a face of a fillet, chamfer or profile blend: `id` (per object), `kind` (\"fillet\", \"chamfer\" or \"profile\") and `role` (\"strip\", \"corner\" or \"runout\")",
            "properties": {
              "id": {
                "type": "integer"
              },
              "kind": {
                "enum": [
                  "fillet",
                  "chamfer",
                  "profile"
                ],
                "type": "string"
              },
              "role": {
                "enum": [
                  "strip",
                  "corner",
                  "runout"
                ],
                "type": "string"
              }
            },
            "required": [
              "id",
              "kind",
              "role"
            ],
            "type": "object"
          },
          "surface": {
            "description": "the analytic surface the face is a chord facet of, or null. `kind` is \"cylinder\" (axis_point, axis, radius), \"sphere\" (center, radius), \"torus\" (center, axis, major_radius, minor_radius) or \"cone\" (apex, axis, half_angle in radians); lengths in meters",
            "properties": {
              "kind": {
                "enum": [
                  "cylinder",
                  "sphere",
                  "torus",
                  "cone"
                ],
                "type": "string"
              }
            },
            "required": [
              "kind"
            ],
            "type": [
              "object",
              "null"
            ]
          }
        },
        "type": "object"
      },
      "type": "array"
    },
    "generation": {
      "minimum": 0,
      "type": "integer"
    },
    "object": {
      "type": "string"
    }
  },
  "required": [
    "object",
    "faces",
    "generation",
    "epoch"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `unknown_occurrence`

### `hew.query.measure`

- **Version:** 1
- **Tier:** Required
- **Class:** read-only
- **Served:** kernel
- **Permission:** model.read

Distances between points, edges, and faces; or the volume, area, and bounding box of a part, group, or instance.

**Params schema:**

```json
{
  "oneOf": [
    {
      "additionalProperties": false,
      "properties": {
        "from": {},
        "to": {}
      },
      "required": [
        "from",
        "to"
      ],
      "type": "object"
    },
    {
      "additionalProperties": false,
      "properties": {
        "exclude": {
          "description": "Object ids, each one of the target's own members, left out of the frame and the measures (needs scope \"own\"); an id that is not an own member is -32602",
          "items": {
            "type": "string"
          },
          "type": "array"
        },
        "id": {
          "description": "a world object, group, or instance; a definition member needs path",
          "type": "string"
        },
        "scope": {
          "default": "all",
          "description": "all (the default) takes every leaf under the target; own takes a container's direct objects and its groups' objects, never a nested instance's members. On an object both are the same",
          "enum": [
            "own",
            "all"
          ],
          "type": "string"
        },
        "solids_only": {
          "default": false,
          "description": "true leaves out Objects that are not closed solids (stray faces, imported surfaces; the ones hew.query.occurrences reports as solid: false) from the frame and the measures. Works with any scope and composes with exclude; when nothing is left it answers as exclude does when it leaves nothing",
          "type": "boolean"
        }
      },
      "required": [
        "id"
      ],
      "type": "object"
    },
    {
      "additionalProperties": false,
      "properties": {
        "exclude": {
          "description": "Object ids, each one of the target's own members, left out of the frame and the measures (needs scope \"own\"); an id that is not an own member is -32602",
          "items": {
            "type": "string"
          },
          "type": "array"
        },
        "path": {
          "description": "an occurrence path [...instances, node]",
          "items": {
            "type": "string"
          },
          "minItems": 1,
          "type": "array"
        },
        "scope": {
          "default": "all",
          "description": "all (the default) takes every leaf under the target; own takes a container's direct objects and its groups' objects, never a nested instance's members. On an object both are the same",
          "enum": [
            "own",
            "all"
          ],
          "type": "string"
        },
        "solids_only": {
          "default": false,
          "description": "true leaves out Objects that are not closed solids (stray faces, imported surfaces; the ones hew.query.occurrences reports as solid: false) from the frame and the measures. Works with any scope and composes with exclude; when nothing is left it answers as exclude does when it leaves nothing",
          "type": "boolean"
        }
      },
      "required": [
        "path"
      ],
      "type": "object"
    }
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "oneOf": [
    {
      "properties": {
        "delta": {
          "type": "array"
        },
        "distance": {
          "type": "number"
        },
        "epoch": {
          "minimum": 0,
          "type": "integer"
        },
        "generation": {
          "minimum": 0,
          "type": "integer"
        }
      },
      "required": [
        "distance",
        "delta",
        "generation",
        "epoch"
      ],
      "type": "object"
    },
    {
      "description": "meters, square meters, cubic meters; groups and instances sum their parts. extents are the sizes of the world-axis-aligned bbox (part-frame extents are hew.query.part_frame's). volume is null when no part is watertight; open parts add nothing to it and are counted in open_leaves",
      "properties": {
        "area": {
          "type": "number"
        },
        "bbox": {
          "properties": {
            "max": {
              "type": "array"
            },
            "min": {
              "type": "array"
            }
          },
          "required": [
            "min",
            "max"
          ],
          "type": "object"
        },
        "epoch": {
          "minimum": 0,
          "type": "integer"
        },
        "extents": {
          "type": "array"
        },
        "generation": {
          "minimum": 0,
          "type": "integer"
        },
        "leaf_count": {
          "type": "integer"
        },
        "open_leaves": {
          "type": "integer"
        },
        "volume": {
          "type": [
            "number",
            "null"
          ]
        }
      },
      "required": [
        "volume",
        "area",
        "bbox",
        "extents",
        "leaf_count",
        "open_leaves",
        "generation",
        "epoch"
      ],
      "type": "object"
    }
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `unknown_occurrence`
- `locator_missed`
- `ambiguous_locator`
- `no_such_point`
- `too_many_occurrences` — This model has more placed parts than Hew can list at once.

### `hew.query.mesh`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** kernel
- **Permission:** model.read

One placement's triangle mesh: positions, normals, indices, and per-triangle face indices, base64.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "id": {
      "description": "a world node's public id",
      "type": "string"
    },
    "path": {
      "description": "an occurrence path, instances first and the node last",
      "items": {
        "type": "string"
      },
      "minItems": 1,
      "type": "array"
    },
    "space": {
      "description": "defaults to world; local is the node's own frame (an instance's definition coordinates)",
      "enum": [
        "world",
        "local"
      ],
      "type": "string"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "epoch": {
      "minimum": 0,
      "type": "integer"
    },
    "face_indices_base64": {
      "description": "u32 little-endian per triangle: the face's index in hew.query.topology's faces, plus its part's face_index_base",
      "type": "string"
    },
    "generation": {
      "minimum": 0,
      "type": "integer"
    },
    "indices_base64": {
      "description": "u32 little-endian, three per triangle, counter-clockwise from outside",
      "type": "string"
    },
    "normals_base64": {
      "description": "f32 little-endian xyz per vertex, unit length",
      "type": "string"
    },
    "parts": {
      "items": {
        "additionalProperties": false,
        "properties": {
          "face_index_base": {
            "minimum": 0,
            "type": "integer"
          },
          "id": {
            "type": "string"
          },
          "index_base": {
            "minimum": 0,
            "type": "integer"
          },
          "index_count": {
            "minimum": 0,
            "type": "integer"
          }
        },
        "required": [
          "id",
          "face_index_base",
          "index_base",
          "index_count"
        ],
        "type": "object"
      },
      "type": "array"
    },
    "positions_base64": {
      "description": "f32 little-endian xyz per vertex",
      "type": "string"
    },
    "triangle_count": {
      "minimum": 0,
      "type": "integer"
    },
    "vertex_count": {
      "minimum": 0,
      "type": "integer"
    }
  },
  "required": [
    "vertex_count",
    "triangle_count",
    "positions_base64",
    "normals_base64",
    "indices_base64",
    "face_indices_base64",
    "parts",
    "generation",
    "epoch"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `unknown_occurrence`
- `mesh_too_large`
- `too_many_occurrences` — This model has more placed parts than Hew can list at once.

### `hew.query.occurrences`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** kernel
- **Permission:** model.read

Every placement in the model with its path and world pose: objects, groups, and instances, nested definitions expanded through each instance.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "include_hidden": {
      "description": "defaults to false: hidden placements are skipped and hidden instances are not descended",
      "type": "boolean"
    },
    "kinds": {
      "description": "which rows to return (never what is traversed); defaults to all three",
      "items": {
        "enum": [
          "object",
          "group",
          "instance"
        ],
        "type": "string"
      },
      "type": "array"
    },
    "roots": {
      "description": "where to start: node ids (world nodes) or occurrence locators {path}; absent is the whole world. Rows come in root order, each root's subtree depth-first, a placement listed once even when two roots reach it",
      "items": {
        "oneOf": [
          {
            "type": "string"
          },
          {
            "additionalProperties": false,
            "properties": {
              "path": {
                "items": {
                  "type": "string"
                },
                "minItems": 1,
                "type": "array"
              }
            },
            "required": [
              "path"
            ],
            "type": "object"
          }
        ]
      },
      "minItems": 1,
      "type": "array"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "epoch": {
      "minimum": 0,
      "type": "integer"
    },
    "generation": {
      "minimum": 0,
      "type": "integer"
    },
    "occurrences": {
      "items": {
        "additionalProperties": false,
        "properties": {
          "definition": {
            "type": [
              "string",
              "null"
            ]
          },
          "definition_name": {
            "type": [
              "string",
              "null"
            ]
          },
          "depth": {
            "minimum": 0,
            "type": "integer"
          },
          "family": {
            "description": "object rows only: the seam family index in hew.doc.health's families, valid for the same document state; null when the object is in no family",
            "type": [
              "integer",
              "null"
            ]
          },
          "family_closed": {
            "description": "object rows only: every shared rim of the family can take a cap; null exactly when family is null",
            "type": [
              "boolean",
              "null"
            ]
          },
          "frozen": {
            "description": "a lock keeps the node from changing: its own, a locked group above it, or a locked shape it is part of (through any placement), or data from a newer Hew does (see newer). Edits to it refuse locked_node, or newer_node when newer data freezes it",
            "type": "boolean"
          },
          "hidden": {
            "description": "effective: the node's own flag and tags, its groups', and every instance on the path",
            "type": "boolean"
          },
          "id": {
            "type": "string"
          },
          "kind": {
            "enum": [
              "object",
              "group",
              "instance"
            ],
            "type": "string"
          },
          "linked": {
            "description": "instance rows only: the definition is a set of linked copies (hew / linked)",
            "type": "boolean"
          },
          "locked": {
            "description": "locked itself: an object's or group's own lock, an instance's component's (shared by every copy)",
            "type": "boolean"
          },
          "material": {
            "description": "an object's base material, an instance's own; null for a group",
            "type": [
              "string",
              "null"
            ]
          },
          "material_effective": {
            "description": "what the node's unpainted faces show: an object's base, else the nearest painted instance on the path; an instance's own, else the nearest painted instance above it; null for a group",
            "type": [
              "string",
              "null"
            ]
          },
          "members": {
            "additionalProperties": false,
            "description": "the node's direct members by kind, in member order: a group's members, an instance's definition's members, three empty lists for an object. Hidden members are left out unless include_hidden",
            "properties": {
              "groups": {
                "items": {
                  "type": "string"
                },
                "type": "array"
              },
              "instances": {
                "items": {
                  "type": "string"
                },
                "type": "array"
              },
              "objects": {
                "items": {
                  "type": "string"
                },
                "type": "array"
              }
            },
            "required": [
              "objects",
              "groups",
              "instances"
            ],
            "type": "object"
          },
          "mirrored": {
            "type": "boolean"
          },
          "name": {
            "type": [
              "string",
              "null"
            ]
          },
          "newer": {
            "additionalProperties": false,
            "description": "present only when the node's row holds data from a newer Hew than this build understands, which a save keeps while the node is untouched. A node frozen only by this has frozen true and locked false",
            "properties": {
              "approx": {
                "description": "this build draws the node approximately",
                "type": "boolean"
              },
              "readonly": {
                "description": "the data makes the node read-only in this build: a node is frozen, a component's contents are (its placements are not)",
                "type": "boolean"
              },
              "since": {
                "description": "the highest release among the features whose data it holds (major.minor.patch); null when none of the data names a feature",
                "type": [
                  "string",
                  "null"
                ]
              }
            },
            "required": [
              "since",
              "readonly",
              "approx"
            ],
            "type": "object"
          },
          "parent": {
            "type": [
              "string",
              "null"
            ]
          },
          "path": {
            "description": "the instances above this node, outermost first; {path: [...path, id]} locates it",
            "items": {
              "type": "string"
            },
            "type": "array"
          },
          "solid": {
            "description": "object rows only: the health verdict is solid (closed and manifold)",
            "type": "boolean"
          },
          "tags": {
            "items": {
              "items": {
                "type": "string"
              },
              "type": "array"
            },
            "type": "array"
          },
          "user_hidden": {
            "type": "boolean"
          },
          "world_pose": {
            "description": "row-major 3×4",
            "items": {
              "type": "number"
            },
            "maxItems": 12,
            "minItems": 12,
            "type": "array"
          }
        },
        "required": [
          "path",
          "id",
          "kind",
          "definition",
          "parent",
          "world_pose",
          "mirrored",
          "hidden",
          "user_hidden",
          "material",
          "material_effective",
          "tags",
          "name",
          "definition_name",
          "depth",
          "locked",
          "frozen",
          "members"
        ],
        "type": "object"
      },
      "type": "array"
    }
  },
  "required": [
    "occurrences",
    "generation",
    "epoch"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `unknown_occurrence`
- `too_many_occurrences` — This model has more placed parts than Hew can list at once.

### `hew.query.part_frame`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** kernel
- **Permission:** model.read

A part measured along its own axes: origin, axes, and extents of one placement.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "exclude": {
      "description": "Object ids, each one of the target's own members, left out of the frame and the measures (needs scope \"own\"); an id that is not an own member is -32602",
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "id": {
      "description": "a world node's public id",
      "type": "string"
    },
    "path": {
      "description": "an occurrence path, instances first and the node last",
      "items": {
        "type": "string"
      },
      "minItems": 1,
      "type": "array"
    },
    "scope": {
      "default": "all",
      "description": "all (the default) takes every leaf under the target; own takes a container's direct objects and its groups' objects, never a nested instance's members. On an object both are the same",
      "enum": [
        "own",
        "all"
      ],
      "type": "string"
    },
    "solids_only": {
      "default": false,
      "description": "true leaves out Objects that are not closed solids (stray faces, imported surfaces; the ones hew.query.occurrences reports as solid: false) from the frame and the measures. Works with any scope and composes with exclude; when nothing is left it answers as exclude does when it leaves nothing",
      "type": "boolean"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "epoch": {
      "minimum": 0,
      "type": "integer"
    },
    "extents": {
      "description": "along x, y, z: [length, width, thickness] for a face frame; the definition's own axis order for an instance",
      "items": {
        "type": "number"
      },
      "maxItems": 3,
      "minItems": 3,
      "type": "array"
    },
    "generation": {
      "minimum": 0,
      "type": "integer"
    },
    "mirrored": {
      "type": "boolean"
    },
    "origin": {
      "items": {
        "type": "number"
      },
      "maxItems": 3,
      "minItems": 3,
      "type": "array"
    },
    "source": {
      "enum": [
        "attribute",
        "definition",
        "face"
      ],
      "type": "string"
    },
    "x": {
      "items": {
        "type": "number"
      },
      "maxItems": 3,
      "minItems": 3,
      "type": "array"
    },
    "y": {
      "items": {
        "type": "number"
      },
      "maxItems": 3,
      "minItems": 3,
      "type": "array"
    },
    "z": {
      "items": {
        "type": "number"
      },
      "maxItems": 3,
      "minItems": 3,
      "type": "array"
    }
  },
  "required": [
    "origin",
    "x",
    "y",
    "z",
    "extents",
    "source",
    "mirrored",
    "generation",
    "epoch"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `unknown_occurrence`
- `no_part_frame` — That part has no faces to measure.
- `too_many_occurrences` — This model has more placed parts than Hew can list at once.

### `hew.query.raycast`

- **Version:** 1
- **Tier:** Required
- **Class:** read-only
- **Served:** kernel
- **Permission:** model.read

First hit along a ray, or every crossing, through any depth of nesting — the programmatic form of clicking.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "all": {
      "description": "list every face crossing along the ray, nearest first (front and back faces both), instead of only the nearest; an empty list is a success",
      "type": "boolean"
    },
    "dir": {
      "items": {
        "type": "number"
      },
      "maxItems": 3,
      "minItems": 3,
      "type": "array"
    },
    "exclude": {
      "description": "world node ids or occurrence locators {path}; each entry and everything under it is ignored by the ray",
      "items": {
        "oneOf": [
          {
            "type": "string"
          },
          {
            "additionalProperties": false,
            "properties": {
              "path": {
                "items": {
                  "type": "string"
                },
                "minItems": 1,
                "type": "array"
              }
            },
            "required": [
              "path"
            ],
            "type": "object"
          }
        ]
      },
      "maxItems": 64,
      "type": "array"
    },
    "include_hidden": {
      "description": "let the ray hit parts that are effectively hidden (user-hidden or on a hidden tag); each hit reports hidden. Default false: hidden parts fall through, as rendering does",
      "type": "boolean"
    },
    "max_distance": {
      "description": "meters along the ray; farther crossings are dropped",
      "exclusiveMinimum": 0,
      "type": "number"
    },
    "origin": {
      "items": {
        "type": "number"
      },
      "maxItems": 3,
      "minItems": 3,
      "type": "array"
    }
  },
  "required": [
    "origin",
    "dir"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "oneOf": [
    {
      "properties": {
        "distance": {
          "type": "number"
        },
        "epoch": {
          "minimum": 0,
          "type": "integer"
        },
        "face": {
          "description": "a face locator {object, at} with at in the object's own frame: world coordinates for an object with no placement above it, the definition's coordinates for one reached through a placement; feed it to hew.query.resolve, hew.material.paint, or hew.solid.push_pull",
          "type": "object"
        },
        "generation": {
          "minimum": 0,
          "type": "integer"
        },
        "hidden": {
          "description": "effective visibility including tags; false unless include_hidden",
          "type": "boolean"
        },
        "kind": {
          "enum": [
            "object",
            "instance"
          ],
          "type": "string"
        },
        "leaf": {
          "description": "the hit Object's public id",
          "type": "string"
        },
        "normal": {
          "type": "array"
        },
        "object": {
          "description": "the world object's or, for a hit inside an instance, the outermost instance's public id",
          "type": "string"
        },
        "path": {
          "description": "the hit part's occurrence path without the part itself (the form hew.query.occurrences uses); [] for a world object",
          "items": {
            "type": "string"
          },
          "type": "array"
        },
        "point": {
          "type": "array"
        }
      },
      "required": [
        "object",
        "kind",
        "point",
        "distance",
        "normal",
        "path",
        "leaf",
        "face",
        "hidden",
        "generation",
        "epoch"
      ],
      "type": "object"
    },
    {
      "properties": {
        "epoch": {
          "minimum": 0,
          "type": "integer"
        },
        "generation": {
          "minimum": 0,
          "type": "integer"
        },
        "hits": {
          "items": {
            "properties": {
              "distance": {
                "type": "number"
              },
              "face": {
                "description": "a face locator {object, at} with at in the object's own frame: world coordinates for an object with no placement above it, the definition's coordinates for one reached through a placement; feed it to hew.query.resolve, hew.material.paint, or hew.solid.push_pull",
                "type": "object"
              },
              "hidden": {
                "description": "effective visibility including tags; false unless include_hidden",
                "type": "boolean"
              },
              "kind": {
                "enum": [
                  "object",
                  "instance"
                ],
                "type": "string"
              },
              "leaf": {
                "description": "the hit Object's public id",
                "type": "string"
              },
              "normal": {
                "type": "array"
              },
              "object": {
                "description": "the world object's or, for a hit inside an instance, the outermost instance's public id",
                "type": "string"
              },
              "path": {
                "description": "the hit part's occurrence path without the part itself (the form hew.query.occurrences uses); [] for a world object",
                "items": {
                  "type": "string"
                },
                "type": "array"
              },
              "point": {
                "type": "array"
              }
            },
            "required": [
              "object",
              "kind",
              "point",
              "distance",
              "normal",
              "path",
              "leaf",
              "face",
              "hidden"
            ],
            "type": "object"
          },
          "maxItems": 1000,
          "type": "array"
        },
        "raycast_hits_capped": {
          "description": "present and true when more than 1,000 crossings were found and the farthest were dropped",
          "type": "boolean"
        }
      },
      "required": [
        "hits",
        "generation",
        "epoch"
      ],
      "type": "object"
    }
  ],
  "type": "object"
}
```

**Refusals:**

- `locator_missed`
- `ambiguous_locator`
- `unknown_entity`
- `unknown_occurrence`
- `too_many_occurrences` — This model has more placed parts than Hew can list at once.

### `hew.query.resolve`

- **Version:** 1
- **Tier:** Required
- **Class:** read-only
- **Served:** kernel
- **Permission:** model.read

Resolve any locator (point, face, edge) to its concrete value without mutating.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "edge": {
      "description": "HEW_API.md §5.2's edge locator: a solid edge by {object,at}, a sketch edge's own public id (\"edg_…\") as a bare string, or a sketch edge by {sketch,at} / {sketch,from,to}"
    },
    "face": {},
    "occurrence": {
      "description": "an occurrence locator {path: [instance, …, leaf]}; answers {occurrence: OccurrenceJson without members, solid, family, or linked}",
      "type": "object"
    },
    "point": {}
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "description": "a resolved \"edge\" carries \"kind\": \"solid\" ({object,from,to}) or \"sketch\" ({id,sketch,from,to,curve})",
  "properties": {
    "epoch": {
      "minimum": 0,
      "type": "integer"
    },
    "generation": {
      "minimum": 0,
      "type": "integer"
    }
  },
  "required": [
    "generation",
    "epoch"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `locator_missed`
- `ambiguous_locator`
- `no_such_point`
- `face_token_unknown`
- `face_token_stale`
- `unknown_occurrence`

### `hew.query.scene`

- **Version:** 1
- **Tier:** Required
- **Class:** read-only
- **Served:** kernel
- **Permission:** model.read

The document tree with per-entity summaries.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "components": {
      "type": "array"
    },
    "document": {
      "type": "object"
    },
    "epoch": {
      "minimum": 0,
      "type": "integer"
    },
    "generation": {
      "minimum": 0,
      "type": "integer"
    },
    "guides": {
      "type": "array"
    },
    "materials": {
      "type": "array"
    },
    "newer_data": {
      "additionalProperties": false,
      "description": "what the document holds from a newer Hew than this build understands, kept as it is when the file is saved",
      "properties": {
        "features": {
          "items": {
            "additionalProperties": false,
            "properties": {
              "approx": {
                "type": "boolean"
              },
              "name": {
                "description": "null for data no feature declaration claims",
                "type": [
                  "string",
                  "null"
                ]
              },
              "owners": {
                "description": "how many entities hold data of this feature",
                "minimum": 0,
                "type": "integer"
              },
              "rule": {
                "description": "keep: carried while its owner exists; tied: carried while the owner is unchanged; readonly: the owner is read-only",
                "enum": [
                  "keep",
                  "tied",
                  "readonly"
                ],
                "type": "string"
              },
              "since": {
                "description": "the release that understands the feature",
                "type": [
                  "string",
                  "null"
                ]
              }
            },
            "required": [
              "name",
              "since",
              "rule",
              "approx",
              "owners"
            ],
            "type": "object"
          },
          "type": "array"
        },
        "leftovers": {
          "description": "kept data that no longer matches the model",
          "items": {
            "additionalProperties": false,
            "properties": {
              "feature": {
                "type": "string"
              },
              "label_key": {
                "type": "string"
              },
              "owner_sid": {
                "description": "the owner's stable id; null when the document owns it",
                "type": [
                  "string",
                  "null"
                ]
              }
            },
            "required": [
              "feature",
              "label_key",
              "owner_sid"
            ],
            "type": "object"
          },
          "type": "array"
        },
        "readonly_owners": {
          "description": "distinct entities (or the document) holding read-only data of a feature this build does not know",
          "minimum": 0,
          "type": "integer"
        },
        "touched": {
          "description": "entities whose tied data a save now would not write",
          "minimum": 0,
          "type": "integer"
        }
      },
      "required": [
        "features",
        "leftovers",
        "touched",
        "readonly_owners"
      ],
      "type": "object"
    },
    "sketches": {
      "description": "each sketch's id, plane, regions, curves and edges; a detached sketch (a shape drawn with `detached`, in no plane's arrangement) also carries \"detached\": true",
      "type": "array"
    },
    "tags": {
      "type": "array"
    },
    "tree": {
      "type": "array"
    }
  },
  "required": [
    "document",
    "tree",
    "sketches",
    "guides",
    "materials",
    "tags",
    "components",
    "generation",
    "epoch"
  ],
  "type": "object"
}
```

**Refusals:** none.

### `hew.query.signature`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** kernel
- **Permission:** model.read

Whether two objects are the same part or mirrored twins: one object's shape and mirror hashes, and its part frame.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "id": {
      "description": "a world node's public id",
      "type": "string"
    },
    "path": {
      "description": "an occurrence path, instances first and the node last",
      "items": {
        "type": "string"
      },
      "minItems": 1,
      "type": "array"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "epoch": {
      "minimum": 0,
      "type": "integer"
    },
    "frame": {
      "additionalProperties": false,
      "description": "the part's face frame (l ≥ w ≥ t, right-handed), as hew.query.part_frame reports it without a hew.part / frame override; origin is the part's minimum corner in that frame and extents its size along x, y, z, so the frame's center is origin + extents / 2 along the axes",
      "properties": {
        "extents": {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        },
        "origin": {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        },
        "x": {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        },
        "y": {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        },
        "z": {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        }
      },
      "required": [
        "origin",
        "x",
        "y",
        "z",
        "extents"
      ],
      "type": "object"
    },
    "generation": {
      "minimum": 0,
      "type": "integer"
    },
    "mirror": {
      "description": "the shape hash of the object's mirror image: a.shape == b.mirror means a and b are mirrored twins",
      "pattern": "^[0-9a-f]{64}$",
      "type": "string"
    },
    "shape": {
      "description": "SHA-256, lowercase hex",
      "pattern": "^[0-9a-f]{64}$",
      "type": "string"
    },
    "symmetric": {
      "description": "shape == mirror: the part is its own mirror image",
      "type": "boolean"
    }
  },
  "required": [
    "shape",
    "mirror",
    "symmetric",
    "frame",
    "generation",
    "epoch"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `unknown_occurrence`
- `not_an_object`
- `no_part_frame` — That part has no faces to measure.
- `too_many_occurrences` — This model has more placed parts than Hew can list at once.

### `hew.query.topology`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** kernel
- **Permission:** model.read

One object's vertices, faces, and edges with their adjacency, planes, and analytic curves.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "id": {
      "description": "a world node's public id",
      "type": "string"
    },
    "path": {
      "description": "an occurrence path, instances first and the node last",
      "items": {
        "type": "string"
      },
      "minItems": 1,
      "type": "array"
    },
    "space": {
      "description": "defaults to world; local is the node's own frame (an instance's definition coordinates)",
      "enum": [
        "world",
        "local"
      ],
      "type": "string"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "edges": {
      "items": {
        "description": "{index, a, b (vertex indices), faces: [face indices, 1 or 2], curve: {kind: \"circle\", center, axis, radius} | null, attrs: the edge's attribute dictionary, {} for none}",
        "type": "object"
      },
      "type": "array"
    },
    "epoch": {
      "minimum": 0,
      "type": "integer"
    },
    "faces": {
      "items": {
        "description": "{index, plane: {point, normal}, outer: [vertex indices], holes: [[...]], material, back_material, surface: {kind: \"cylinder\", axis_point, axis, radius} | null, area, attrs: the face's attribute dictionary, {} for none}",
        "type": "object"
      },
      "type": "array"
    },
    "generation": {
      "minimum": 0,
      "type": "integer"
    },
    "object": {
      "type": "string"
    },
    "vertices": {
      "items": {
        "items": {
          "type": "number"
        },
        "maxItems": 3,
        "minItems": 3,
        "type": "array"
      },
      "type": "array"
    }
  },
  "required": [
    "object",
    "vertices",
    "faces",
    "edges",
    "generation",
    "epoch"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `unknown_occurrence`
- `not_an_object`

## hew.scenes

### `hew.scenes.add`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Add a Scene capturing the document's current view state. Records no undo entry (§6.4).

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "after": {
      "description": "insert after this Scene's id; appended at the end when omitted",
      "type": "string"
    },
    "camera": {
      "additionalProperties": false,
      "description": "an explicit camera to capture — no named-view shorthand, a Scene captures a concrete eye/target, not a fitted view; when omitted and the camera property is captured, falls back to the document's own saved working camera",
      "properties": {
        "eye": {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        },
        "fov_deg": {
          "description": "perspective only; defaults to 35",
          "type": "number"
        },
        "parallel_height": {
          "description": "the height the view spans at the target, meters (what a parallel view frames); defaults to what the perspective view spans there",
          "type": "number"
        },
        "projection": {
          "enum": [
            "perspective",
            "parallel"
          ],
          "type": "string"
        },
        "target": {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        },
        "up": {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        }
      },
      "required": [
        "eye",
        "target"
      ],
      "type": "object"
    },
    "description": {
      "type": "string"
    },
    "display": {
      "additionalProperties": false,
      "description": "opaque editor display toggles: stored and returned, never interpreted by the kernel",
      "properties": {
        "axes": {
          "type": "boolean"
        },
        "grid": {
          "type": "boolean"
        },
        "guides": {
          "type": "boolean"
        }
      },
      "required": [
        "grid",
        "axes",
        "guides"
      ],
      "type": "object"
    },
    "name": {
      "description": "must be non-empty and unused; auto-named \"Scene N\" when omitted",
      "type": "string"
    },
    "properties": {
      "additionalProperties": false,
      "description": "which of the five capturable properties to (re-)capture; each defaults to true",
      "properties": {
        "camera": {
          "type": "boolean"
        },
        "display": {
          "type": "boolean"
        },
        "hidden_nodes": {
          "type": "boolean"
        },
        "hidden_tags": {
          "type": "boolean"
        },
        "section": {
          "type": "boolean"
        }
      },
      "type": "object"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "id": {
      "type": "string"
    },
    "name": {
      "type": "string"
    },
    "sid": {
      "type": "integer"
    }
  },
  "required": [
    "id",
    "sid",
    "name"
  ],
  "type": "object"
}
```

**Refusals:**

- `duplicate_scene_name` — A Scene with that name already exists. Choose a different name.
- `empty_scene_name` — A Scene needs a name.
- `unknown_scene` — That Scene no longer exists — it may have been deleted.

### `hew.scenes.apply`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Apply a Scene: write its captured camera/hidden-set/section state into the document. Records no undo entry (§6.4).

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "id": {
      "type": "string"
    }
  },
  "required": [
    "id"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "description": "each key present only when the Scene captured that property; hidden_object_ids/hidden_instance_ids appear as a pair (possibly empty arrays) whenever hidden_nodes or hidden_tags is captured, and are OMITTED entirely — not empty-arrayed — when neither is, so a partial-capture Scene can never read as \"show everything\"",
  "properties": {
    "camera": {
      "properties": {
        "eye": {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        },
        "fov_deg": {
          "type": "number"
        },
        "parallel_height": {
          "description": "the height the view spans at the target, meters",
          "type": "number"
        },
        "projection": {
          "enum": [
            "perspective",
            "parallel"
          ],
          "type": "string"
        },
        "target": {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        },
        "up": {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        }
      },
      "required": [
        "eye",
        "target",
        "up",
        "projection",
        "fov_deg",
        "parallel_height"
      ],
      "type": "object"
    },
    "hidden_instance_ids": {
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "hidden_object_ids": {
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "section": {
      "description": "null means captured-but-no-plane-placed",
      "oneOf": [
        {
          "type": "null"
        },
        {
          "properties": {
            "active": {
              "type": "boolean"
            },
            "normal": {
              "items": {
                "type": "number"
              },
              "maxItems": 3,
              "minItems": 3,
              "type": "array"
            },
            "origin": {
              "items": {
                "type": "number"
              },
              "maxItems": 3,
              "minItems": 3,
              "type": "array"
            }
          },
          "required": [
            "origin",
            "normal",
            "active"
          ],
          "type": "object"
        }
      ]
    }
  },
  "type": "object"
}
```

**Refusals:**

- `unknown_scene` — That Scene no longer exists — it may have been deleted.

### `hew.scenes.describe`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.read

Set a Scene's free-text description. Records no undo entry (§6.4).

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "description": {
      "type": "string"
    },
    "id": {
      "type": "string"
    }
  },
  "required": [
    "id",
    "description"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `unknown_scene` — That Scene no longer exists — it may have been deleted.

### `hew.scenes.list`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** kernel
- **Permission:** model.read

Every Scene, in tab order.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "scenes": {
      "items": {
        "description": "camera/display are present only when that property is captured AND has something to report; section is present (possibly null) whenever the section property is captured",
        "properties": {
          "camera": {
            "properties": {
              "eye": {
                "items": {
                  "type": "number"
                },
                "maxItems": 3,
                "minItems": 3,
                "type": "array"
              },
              "fov_deg": {
                "type": "number"
              },
              "parallel_height": {
                "description": "the height the view spans at the target, meters",
                "type": "number"
              },
              "projection": {
                "enum": [
                  "perspective",
                  "parallel"
                ],
                "type": "string"
              },
              "target": {
                "items": {
                  "type": "number"
                },
                "maxItems": 3,
                "minItems": 3,
                "type": "array"
              },
              "up": {
                "items": {
                  "type": "number"
                },
                "maxItems": 3,
                "minItems": 3,
                "type": "array"
              }
            },
            "required": [
              "eye",
              "target",
              "up",
              "projection",
              "fov_deg",
              "parallel_height"
            ],
            "type": "object"
          },
          "delay_s": {
            "description": "the Scene's own delay in seconds; null is the document's own",
            "type": [
              "number",
              "null"
            ]
          },
          "description": {
            "type": "string"
          },
          "display": {
            "additionalProperties": false,
            "description": "opaque editor display toggles: stored and returned, never interpreted by the kernel",
            "properties": {
              "axes": {
                "type": "boolean"
              },
              "grid": {
                "type": "boolean"
              },
              "guides": {
                "type": "boolean"
              }
            },
            "required": [
              "grid",
              "axes",
              "guides"
            ],
            "type": "object"
          },
          "id": {
            "type": "string"
          },
          "name": {
            "type": "string"
          },
          "props": {
            "properties": {
              "camera": {
                "type": "boolean"
              },
              "display": {
                "type": "boolean"
              },
              "hidden_nodes": {
                "type": "boolean"
              },
              "hidden_tags": {
                "type": "boolean"
              },
              "section": {
                "type": "boolean"
              }
            },
            "required": [
              "camera",
              "hidden_nodes",
              "hidden_tags",
              "section",
              "display"
            ],
            "type": "object"
          },
          "section": {
            "description": "null means captured-but-no-plane-placed",
            "oneOf": [
              {
                "type": "null"
              },
              {
                "properties": {
                  "active": {
                    "type": "boolean"
                  },
                  "normal": {
                    "items": {
                      "type": "number"
                    },
                    "maxItems": 3,
                    "minItems": 3,
                    "type": "array"
                  },
                  "origin": {
                    "items": {
                      "type": "number"
                    },
                    "maxItems": 3,
                    "minItems": 3,
                    "type": "array"
                  }
                },
                "required": [
                  "origin",
                  "normal",
                  "active"
                ],
                "type": "object"
              }
            ]
          },
          "sid": {
            "type": "integer"
          },
          "transition_s": {
            "description": "the Scene's own transition time in seconds; null is the document's own",
            "type": [
              "number",
              "null"
            ]
          },
          "view_style": {
            "description": "the look the Scene restores with its display property: backdrop (sRGB background, sky and ground or null) and whether the model axes are drawn; captured from the document's own view style, so absent for a document shown Hew's way",
            "properties": {
              "axes": {
                "type": "boolean"
              },
              "background": {
                "items": {
                  "type": "integer"
                },
                "maxItems": 3,
                "minItems": 3,
                "type": "array"
              },
              "ground": {
                "oneOf": [
                  {
                    "items": {
                      "type": "integer"
                    },
                    "maxItems": 3,
                    "minItems": 3,
                    "type": "array"
                  },
                  {
                    "type": "null"
                  }
                ]
              },
              "sky": {
                "oneOf": [
                  {
                    "items": {
                      "type": "integer"
                    },
                    "maxItems": 3,
                    "minItems": 3,
                    "type": "array"
                  },
                  {
                    "type": "null"
                  }
                ]
              }
            },
            "required": [
              "background",
              "sky",
              "ground",
              "axes"
            ],
            "type": "object"
          }
        },
        "required": [
          "id",
          "sid",
          "name",
          "description",
          "props"
        ],
        "type": "object"
      },
      "type": "array"
    }
  },
  "required": [
    "scenes"
  ],
  "type": "object"
}
```

**Refusals:** none.

### `hew.scenes.remove`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Delete a Scene. Records no undo entry (§6.4).

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "id": {
      "type": "string"
    }
  },
  "required": [
    "id"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `unknown_scene` — That Scene no longer exists — it may have been deleted.

### `hew.scenes.rename`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Rename a Scene. Records no undo entry (§6.4).

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "id": {
      "type": "string"
    },
    "name": {
      "type": "string"
    }
  },
  "required": [
    "id",
    "name"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `unknown_scene` — That Scene no longer exists — it may have been deleted.
- `duplicate_scene_name` — A Scene with that name already exists. Choose a different name.
- `empty_scene_name` — A Scene needs a name.

### `hew.scenes.reorder`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Move a Scene to a new position in tab order. Records no undo entry (§6.4).

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "id": {
      "type": "string"
    },
    "index": {
      "description": "tab-order position; clamped to the end for an out-of-range index, never refused",
      "minimum": 0,
      "type": "integer"
    }
  },
  "required": [
    "id",
    "index"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `unknown_scene` — That Scene no longer exists — it may have been deleted.

### `hew.scenes.update`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Re-capture a Scene's properties from the document's current state, and/or set its own transition and delay times. Records no undo entry (§6.4).

**Params schema:**

```json
{
  "additionalProperties": false,
  "description": "properties defaults to the Scene's currently captured set (re-capture, never widen) when omitted; with only transition_s/delay_s given, nothing is re-captured",
  "properties": {
    "camera": {
      "additionalProperties": false,
      "description": "an explicit camera to capture — no named-view shorthand, a Scene captures a concrete eye/target, not a fitted view; when omitted and the camera property is captured, falls back to the document's own saved working camera",
      "properties": {
        "eye": {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        },
        "fov_deg": {
          "description": "perspective only; defaults to 35",
          "type": "number"
        },
        "parallel_height": {
          "description": "the height the view spans at the target, meters (what a parallel view frames); defaults to what the perspective view spans there",
          "type": "number"
        },
        "projection": {
          "enum": [
            "perspective",
            "parallel"
          ],
          "type": "string"
        },
        "target": {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        },
        "up": {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        }
      },
      "required": [
        "eye",
        "target"
      ],
      "type": "object"
    },
    "delay_s": {
      "description": "the Scene's own delay in seconds; null returns it to the document's own",
      "minimum": 0,
      "type": [
        "number",
        "null"
      ]
    },
    "display": {
      "additionalProperties": false,
      "description": "opaque editor display toggles: stored and returned, never interpreted by the kernel",
      "properties": {
        "axes": {
          "type": "boolean"
        },
        "grid": {
          "type": "boolean"
        },
        "guides": {
          "type": "boolean"
        }
      },
      "required": [
        "grid",
        "axes",
        "guides"
      ],
      "type": "object"
    },
    "id": {
      "type": "string"
    },
    "properties": {
      "additionalProperties": false,
      "description": "which of the five capturable properties to (re-)capture; each defaults to true",
      "properties": {
        "camera": {
          "type": "boolean"
        },
        "display": {
          "type": "boolean"
        },
        "hidden_nodes": {
          "type": "boolean"
        },
        "hidden_tags": {
          "type": "boolean"
        },
        "section": {
          "type": "boolean"
        }
      },
      "type": "object"
    },
    "transition_s": {
      "description": "the Scene's own transition time in seconds; null returns it to the document's own",
      "minimum": 0,
      "type": [
        "number",
        "null"
      ]
    }
  },
  "required": [
    "id"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `unknown_scene` — That Scene no longer exists — it may have been deleted.

## hew.selection

### `hew.selection.clear`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** host
- **Permission:** view

Clear the app's selection.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "epoch": {
      "minimum": 0,
      "type": "integer"
    },
    "generation": {
      "minimum": 0,
      "type": "integer"
    },
    "ids": {
      "description": "public ids in pick order; index 0 is the primary",
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "primary": {
      "type": [
        "string",
        "null"
      ]
    }
  },
  "required": [
    "ids",
    "primary",
    "generation",
    "epoch"
  ],
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`

### `hew.selection.get`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** host
- **Permission:** view

The app's selection: public ids in pick order, the primary first. A drafting selection reads as empty.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "epoch": {
      "minimum": 0,
      "type": "integer"
    },
    "generation": {
      "minimum": 0,
      "type": "integer"
    },
    "ids": {
      "description": "public ids in pick order; index 0 is the primary",
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "primary": {
      "type": [
        "string",
        "null"
      ]
    }
  },
  "required": [
    "ids",
    "primary",
    "generation",
    "epoch"
  ],
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`

### `hew.selection.set`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** host
- **Permission:** view

Change the app's selection: replace it (the default), or add, subtract, or toggle the named entities. Objects, groups, instances, sketches, guides, and annotations mix in any count. Hidden entities refuse.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "id": {
      "description": "The same as `ids`; give one of the two, not both.",
      "type": "string"
    },
    "ids": {
      "description": "objects, groups, instances, sketches, guides, and annotations, in pick order",
      "items": {
        "type": "string"
      },
      "maxItems": 10000,
      "type": "array"
    },
    "mode": {
      "description": "defaults to replace",
      "enum": [
        "replace",
        "add",
        "subtract",
        "toggle"
      ],
      "type": "string"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "epoch": {
      "minimum": 0,
      "type": "integer"
    },
    "generation": {
      "minimum": 0,
      "type": "integer"
    },
    "ids": {
      "description": "public ids in pick order; index 0 is the primary",
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "primary": {
      "type": [
        "string",
        "null"
      ]
    }
  },
  "required": [
    "ids",
    "primary",
    "generation",
    "epoch"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `selection_target_not_visible`
- `host_capability_missing`

## hew.sketch

### `hew.sketch.copy`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Copy drawing units on a plane by an offset.

**Params schema:**

```json
{
  "properties": {
    "offset": {
      "items": {
        "type": "number"
      },
      "maxItems": 3,
      "minItems": 3,
      "type": "array"
    },
    "plane": {
      "description": "HEW_API.md §7 plane spec: {ground:true} | {origin,normal[,x_axis]} | {face:<locator>} | {sketch:<id>}",
      "type": "object"
    },
    "units": {
      "description": "unit keys from hew.sketch.units: isl_<hex16> (an island: all its edges), edg_<hex16> (one edge), crv_<hex16> (every facet of one circle), rgn_<hex16> (a region's ring edges that are drawing edges)",
      "items": {
        "type": "string"
      },
      "minItems": 1,
      "type": "array"
    }
  },
  "required": [
    "plane",
    "units",
    "offset"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "description": "the plane units the edit made (new keys after the edit); empty for delete",
  "properties": {
    "faces_closed": {
      "description": "present when the edit closed a face on another plane (a loop on one plane is a face, whichever sketches hold its lines): the sketches that now hold such a face; a face a solid consumed in the same step is not listed",
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "solid": {
      "description": "present when the edit's faces enclosed a space and became a solid in the same undo step: the first such solid; `grew` when the shape closed against an existing solid and that solid grew (its new id is `object_id`, carrying the old one's name and tags)",
      "properties": {
        "grew": {
          "type": "boolean"
        },
        "object_id": {
          "type": "string"
        }
      },
      "required": [
        "object_id",
        "grew"
      ],
      "type": "object"
    },
    "units": {
      "description": "the plane units the call touched: every drawing edge lying along what was drawn, then every region whose boundary carries it",
      "items": {
        "properties": {
          "detached": {
            "description": "true on a free store that is a detached sketch; absent otherwise",
            "type": "boolean"
          },
          "key": {
            "description": "edg_<hex16> or rgn_<hex16>, as hew.sketch.units lists them",
            "type": "string"
          },
          "kind": {
            "enum": [
              "edge",
              "region"
            ],
            "type": "string"
          },
          "object_id": {
            "description": "the owning solid, for topology and owned",
            "type": "string"
          },
          "sketch_id": {
            "description": "the sketch holding the drawing, for owned and free when it has one",
            "type": "string"
          },
          "store": {
            "description": "topology: the solid's own face structure; owned: drawing kept on the solid's face; free: drawing over no face",
            "enum": [
              "topology",
              "owned",
              "free"
            ],
            "type": "string"
          }
        },
        "required": [
          "kind",
          "key",
          "store"
        ],
        "type": "object"
      },
      "type": "array"
    }
  },
  "required": [
    "units"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_unit`
- `draft_boundary_edge_touched` — A solid's own edges can't be moved or erased by drawing. Push/Pull or a boolean changes the solid itself.
- `unknown_sketch` — That sketch is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_entity`
- `locator_missed`
- `ambiguous_locator`
- `point_off_plane` — That point isn't on the drawing surface. Send a point that lies on the sketch's plane or face.
- `degenerate_segment` — The line's two ends are the same point. Send two different points.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.sketch.delete`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Delete drawing units from a plane.

**Params schema:**

```json
{
  "properties": {
    "plane": {
      "description": "HEW_API.md §7 plane spec: {ground:true} | {origin,normal[,x_axis]} | {face:<locator>} | {sketch:<id>}",
      "type": "object"
    },
    "units": {
      "description": "unit keys from hew.sketch.units: isl_<hex16> (an island: all its edges), edg_<hex16> (one edge), crv_<hex16> (every facet of one circle), rgn_<hex16> (a region's ring edges that are drawing edges)",
      "items": {
        "type": "string"
      },
      "minItems": 1,
      "type": "array"
    }
  },
  "required": [
    "plane",
    "units"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "description": "the plane units the edit made (new keys after the edit); empty for delete",
  "properties": {
    "units": {
      "description": "the plane units the call touched: every drawing edge lying along what was drawn, then every region whose boundary carries it",
      "items": {
        "properties": {
          "detached": {
            "description": "true on a free store that is a detached sketch; absent otherwise",
            "type": "boolean"
          },
          "key": {
            "description": "edg_<hex16> or rgn_<hex16>, as hew.sketch.units lists them",
            "type": "string"
          },
          "kind": {
            "enum": [
              "edge",
              "region"
            ],
            "type": "string"
          },
          "object_id": {
            "description": "the owning solid, for topology and owned",
            "type": "string"
          },
          "sketch_id": {
            "description": "the sketch holding the drawing, for owned and free when it has one",
            "type": "string"
          },
          "store": {
            "description": "topology: the solid's own face structure; owned: drawing kept on the solid's face; free: drawing over no face",
            "enum": [
              "topology",
              "owned",
              "free"
            ],
            "type": "string"
          }
        },
        "required": [
          "kind",
          "key",
          "store"
        ],
        "type": "object"
      },
      "type": "array"
    }
  },
  "required": [
    "units"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_unit`
- `draft_boundary_edge_touched` — A solid's own edges can't be moved or erased by drawing. Push/Pull or a boolean changes the solid itself.
- `unknown_sketch` — That sketch is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_entity`
- `locator_missed`
- `ambiguous_locator`
- `point_off_plane` — That point isn't on the drawing surface. Send a point that lies on the sketch's plane or face.
- `degenerate_segment` — The line's two ends are the same point. Send two different points.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.sketch.draw_arc`

- **Version:** 1
- **Tier:** Required
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Draw an arc on a plane spec. On a face of a locked Object the shape is drawn detached, as if `detached: true`.

**Params schema:**

```json
{
  "properties": {
    "center": {
      "oneOf": [
        {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        },
        {
          "description": "a derived-point locator (HEW_API.md §5.3)",
          "type": "object"
        }
      ]
    },
    "close": {
      "description": "how the arc's ends are closed: \"open\" (default, a bare arc), \"pie\" (closed wedge — two radii to the center), or \"segment\" (closed circular segment — the chord). \"pie\"/\"segment\" commit a closed profile (a region in plane/sketch mode, a SplitFaceInner loop in face mode) like draw_rect/draw_circle, and need at least 2 segments (see \"segments\"). Must be \"open\" when the sweep is a full turn (already closed).",
      "enum": [
        "open",
        "pie",
        "segment"
      ],
      "type": "string"
    },
    "detached": {
      "description": "keep the shape detached: it joins no face or drawing on its plane, and extruding it always makes a new Object; default false. Refused (invalid params) with a {sketch} plane spec, whose own flag decides",
      "type": "boolean"
    },
    "end_angle": {
      "description": "radians",
      "type": "number"
    },
    "expect": {
      "description": "refuse unexpected_region_count, drawing nothing, unless the result would list exactly one region. Invalid for a draw on a face, which lists none; a detached draw is counted.",
      "enum": [
        "one_region"
      ],
      "type": "string"
    },
    "plane": {
      "description": "HEW_API.md §7 plane spec: {ground:true} | {origin,normal[,x_axis]} | {face:<locator>} | {sketch:<id>}",
      "type": "object"
    },
    "radius": {
      "exclusiveMinimum": 0,
      "type": "number"
    },
    "segments": {
      "description": "facet count; defaults proportionally to the sweep, capped at MAX_CIRCLE_SEGMENTS = 1024. A single chord (1) is fine for close: \"open\", but close: \"pie\"/\"segment\" needs at least 2 — a single chord can't form a non-degenerate closed loop — and the proportional default is floored at 2 for those modes too.",
      "type": "integer"
    },
    "start_angle": {
      "description": "radians",
      "type": "number"
    }
  },
  "required": [
    "plane",
    "center",
    "radius",
    "start_angle",
    "end_angle"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "oneOf": [
    {
      "description": "drawing on the ground, a new plane, or into a sketch; also every `detached: true` draw, which makes one new detached sketch whatever the plane spec, and every draw on a face of a locked Object",
      "properties": {
        "curve_id": {
          "description": "present when this command began a curve chain",
          "type": "string"
        },
        "faces_closed": {
          "description": "present when the edit closed a face on another plane (a loop on one plane is a face, whichever sketches hold its lines): the sketches that now hold such a face; a face a solid consumed in the same step is not listed",
          "items": {
            "type": "string"
          },
          "type": "array"
        },
        "region_id": {
          "description": "present when exactly one region resulted (HEW_API.md §6.1's example)",
          "type": "string"
        },
        "region_ids": {
          "items": {
            "type": "string"
          },
          "type": "array"
        },
        "sketch": {
          "type": "string"
        },
        "solid": {
          "description": "present when the edit's faces enclosed a space and became a solid in the same undo step: the first such solid; `grew` when the shape closed against an existing solid and that solid grew (its new id is `object_id`, carrying the old one's name and tags)",
          "properties": {
            "grew": {
              "type": "boolean"
            },
            "object_id": {
              "type": "string"
            }
          },
          "required": [
            "object_id",
            "grew"
          ],
          "type": "object"
        }
      },
      "required": [
        "sketch",
        "region_ids"
      ],
      "type": "object"
    },
    {
      "description": "on-face drawing (plane spec {\"face\": <locator>}) draws through the drafting engine instead of creating a sketch region; `units` lists the plane units the draw touched; mints transaction-scoped face tokens \"a\"/\"b\" (an open sweep — a plain boundary-to-boundary cut) or \"face\"/\"parent\" (a full-turn sweep, or a pie/segment close — closed, imprinted like a circle) (HEW_API.md §5.2/§5.4) when the draw produced a face",
      "properties": {
        "faces_closed": {
          "description": "present when the edit closed a face on another plane (a loop on one plane is a face, whichever sketches hold its lines): the sketches that now hold such a face; a face a solid consumed in the same step is not listed",
          "items": {
            "type": "string"
          },
          "type": "array"
        },
        "object_id": {
          "type": "string"
        },
        "solid": {
          "description": "present when the edit's faces enclosed a space and became a solid in the same undo step: the first such solid; `grew` when the shape closed against an existing solid and that solid grew (its new id is `object_id`, carrying the old one's name and tags)",
          "properties": {
            "grew": {
              "type": "boolean"
            },
            "object_id": {
              "type": "string"
            }
          },
          "required": [
            "object_id",
            "grew"
          ],
          "type": "object"
        },
        "units": {
          "description": "the plane units the call touched: every drawing edge lying along what was drawn, then every region whose boundary carries it",
          "items": {
            "properties": {
              "detached": {
                "description": "true on a free store that is a detached sketch; absent otherwise",
                "type": "boolean"
              },
              "key": {
                "description": "edg_<hex16> or rgn_<hex16>, as hew.sketch.units lists them",
                "type": "string"
              },
              "kind": {
                "enum": [
                  "edge",
                  "region"
                ],
                "type": "string"
              },
              "object_id": {
                "description": "the owning solid, for topology and owned",
                "type": "string"
              },
              "sketch_id": {
                "description": "the sketch holding the drawing, for owned and free when it has one",
                "type": "string"
              },
              "store": {
                "description": "topology: the solid's own face structure; owned: drawing kept on the solid's face; free: drawing over no face",
                "enum": [
                  "topology",
                  "owned",
                  "free"
                ],
                "type": "string"
              }
            },
            "required": [
              "kind",
              "key",
              "store"
            ],
            "type": "object"
          },
          "type": "array"
        }
      },
      "required": [
        "object_id",
        "units"
      ],
      "type": "object"
    }
  ]
}
```

**Refusals:**

- `point_off_plane` — That point isn't on the drawing surface. Send a point that lies on the sketch's plane or face.
- `degenerate_curve` — That circle or arc is too small to keep. Send a larger radius.
- `degenerate_segment` — The line's two ends are the same point. Send two different points.
- `unknown_sketch` — That sketch is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `endpoint_near_miss`
- `segments_above_cap` — That is more segments than a circle can hold. Enter a smaller count.
- `unknown_entity`
- `locator_missed`
- `ambiguous_locator`
- `curve_claim_off_loop` — The drawn outline and its circle disagree, so the imprint was refused. Redraw the circle; if it keeps failing, use Report Bug.
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_face` — That face is no longer there. The model changed since it was read. Query the object's faces again and pick a current one.
- `point_not_on_face` — Part of the line leaves the face. Keep every point on the face being split.
- `would_corrupt` — That edit would damage the surrounding geometry, so it was refused. Adjust the shape slightly and try again.
- `unexpected_region_count`
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.sketch.draw_circle`

- **Version:** 1
- **Tier:** Required
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Draw a circle on a plane spec. On a face of a locked Object the shape is drawn detached, as if `detached: true`.

**Params schema:**

```json
{
  "properties": {
    "center": {
      "oneOf": [
        {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        },
        {
          "description": "a derived-point locator (HEW_API.md §5.3)",
          "type": "object"
        }
      ]
    },
    "detached": {
      "description": "keep the shape detached: it joins no face or drawing on its plane, and extruding it always makes a new Object; default false. Refused (invalid params) with a {sketch} plane spec, whose own flag decides",
      "type": "boolean"
    },
    "expect": {
      "description": "refuse unexpected_region_count, drawing nothing, unless the result would list exactly one region. Invalid for a draw on a face, which lists none; a detached draw is counted.",
      "enum": [
        "one_region"
      ],
      "type": "string"
    },
    "plane": {
      "description": "HEW_API.md §7 plane spec: {ground:true} | {origin,normal[,x_axis]} | {face:<locator>} | {sketch:<id>}",
      "type": "object"
    },
    "radius": {
      "exclusiveMinimum": 0,
      "type": "number"
    },
    "segments": {
      "description": "facet count; defaults to 48, must fall in [MIN_CIRCLE_SEGMENTS, MAX_CIRCLE_SEGMENTS] = [24, 1024]",
      "type": "integer"
    }
  },
  "required": [
    "plane",
    "center",
    "radius"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "oneOf": [
    {
      "description": "drawing on the ground, a new plane, or into a sketch; also every `detached: true` draw, which makes one new detached sketch whatever the plane spec, and every draw on a face of a locked Object",
      "properties": {
        "curve_id": {
          "description": "present when this command began a curve chain",
          "type": "string"
        },
        "faces_closed": {
          "description": "present when the edit closed a face on another plane (a loop on one plane is a face, whichever sketches hold its lines): the sketches that now hold such a face; a face a solid consumed in the same step is not listed",
          "items": {
            "type": "string"
          },
          "type": "array"
        },
        "region_id": {
          "description": "present when exactly one region resulted (HEW_API.md §6.1's example)",
          "type": "string"
        },
        "region_ids": {
          "items": {
            "type": "string"
          },
          "type": "array"
        },
        "sketch": {
          "type": "string"
        },
        "solid": {
          "description": "present when the edit's faces enclosed a space and became a solid in the same undo step: the first such solid; `grew` when the shape closed against an existing solid and that solid grew (its new id is `object_id`, carrying the old one's name and tags)",
          "properties": {
            "grew": {
              "type": "boolean"
            },
            "object_id": {
              "type": "string"
            }
          },
          "required": [
            "object_id",
            "grew"
          ],
          "type": "object"
        }
      },
      "required": [
        "sketch",
        "region_ids"
      ],
      "type": "object"
    },
    {
      "description": "on-face drawing (plane spec {\"face\": <locator>}) draws through the drafting engine instead of creating a sketch region; `units` lists the plane units the draw touched; mints transaction-scoped face tokens \"face\" (the new sub-face) and \"parent\" (the reshaped parent, now carrying the loop as a hole) (HEW_API.md §5.2/§5.4) when the draw produced a face",
      "properties": {
        "faces_closed": {
          "description": "present when the edit closed a face on another plane (a loop on one plane is a face, whichever sketches hold its lines): the sketches that now hold such a face; a face a solid consumed in the same step is not listed",
          "items": {
            "type": "string"
          },
          "type": "array"
        },
        "object_id": {
          "type": "string"
        },
        "solid": {
          "description": "present when the edit's faces enclosed a space and became a solid in the same undo step: the first such solid; `grew` when the shape closed against an existing solid and that solid grew (its new id is `object_id`, carrying the old one's name and tags)",
          "properties": {
            "grew": {
              "type": "boolean"
            },
            "object_id": {
              "type": "string"
            }
          },
          "required": [
            "object_id",
            "grew"
          ],
          "type": "object"
        },
        "units": {
          "description": "the plane units the call touched: every drawing edge lying along what was drawn, then every region whose boundary carries it",
          "items": {
            "properties": {
              "detached": {
                "description": "true on a free store that is a detached sketch; absent otherwise",
                "type": "boolean"
              },
              "key": {
                "description": "edg_<hex16> or rgn_<hex16>, as hew.sketch.units lists them",
                "type": "string"
              },
              "kind": {
                "enum": [
                  "edge",
                  "region"
                ],
                "type": "string"
              },
              "object_id": {
                "description": "the owning solid, for topology and owned",
                "type": "string"
              },
              "sketch_id": {
                "description": "the sketch holding the drawing, for owned and free when it has one",
                "type": "string"
              },
              "store": {
                "description": "topology: the solid's own face structure; owned: drawing kept on the solid's face; free: drawing over no face",
                "enum": [
                  "topology",
                  "owned",
                  "free"
                ],
                "type": "string"
              }
            },
            "required": [
              "kind",
              "key",
              "store"
            ],
            "type": "object"
          },
          "type": "array"
        }
      },
      "required": [
        "object_id",
        "units"
      ],
      "type": "object"
    }
  ]
}
```

**Refusals:**

- `point_off_plane` — That point isn't on the drawing surface. Send a point that lies on the sketch's plane or face.
- `degenerate_curve` — That circle or arc is too small to keep. Send a larger radius.
- `degenerate_segment` — The line's two ends are the same point. Send two different points.
- `unknown_sketch` — That sketch is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `segments_below_floor` — A circle needs at least 24 segments — below that it stops being a circle and becomes a polygon. Use the Polygon tool for a coarser shape.
- `segments_above_cap` — That is more segments than a circle can hold. Enter a smaller count.
- `unknown_entity`
- `locator_missed`
- `ambiguous_locator`
- `curve_claim_off_loop` — The drawn outline and its circle disagree, so the imprint was refused. Redraw the circle; if it keeps failing, use Report Bug.
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_face` — That face is no longer there. The model changed since it was read. Query the object's faces again and pick a current one.
- `point_not_on_face` — Part of the line leaves the face. Keep every point on the face being split.
- `would_corrupt` — That edit would damage the surrounding geometry, so it was refused. Adjust the shape slightly and try again.
- `unexpected_region_count`
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.sketch.draw_line`

- **Version:** 1
- **Tier:** Required
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Draw a line (chain) on a plane spec. On a face of a locked Object the shape is drawn detached, as if `detached: true`.

**Params schema:**

```json
{
  "properties": {
    "detached": {
      "description": "keep the shape detached: it joins no face or drawing on its plane, and extruding it always makes a new Object; default false. Refused (invalid params) with a {sketch} plane spec, whose own flag decides",
      "type": "boolean"
    },
    "expect": {
      "description": "refuse unexpected_region_count, drawing nothing, unless the result would list exactly one region. Invalid for a draw on a face, which lists none; a detached draw is counted.",
      "enum": [
        "one_region"
      ],
      "type": "string"
    },
    "plane": {
      "description": "HEW_API.md §7 plane spec: {ground:true} | {origin,normal[,x_axis]} | {face:<locator>} | {sketch:<id>}",
      "type": "object"
    },
    "points": {
      "items": {
        "oneOf": [
          {
            "items": {
              "type": "number"
            },
            "maxItems": 3,
            "minItems": 3,
            "type": "array"
          },
          {
            "description": "a derived-point locator (HEW_API.md §5.3)",
            "type": "object"
          }
        ]
      },
      "minItems": 2,
      "type": "array"
    }
  },
  "required": [
    "plane",
    "points"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "oneOf": [
    {
      "description": "drawing on the ground, a new plane, or into a sketch; also every `detached: true` draw, which makes one new detached sketch whatever the plane spec, and every draw on a face of a locked Object",
      "properties": {
        "curve_id": {
          "description": "present when this command began a curve chain",
          "type": "string"
        },
        "faces_closed": {
          "description": "present when the edit closed a face on another plane (a loop on one plane is a face, whichever sketches hold its lines): the sketches that now hold such a face; a face a solid consumed in the same step is not listed",
          "items": {
            "type": "string"
          },
          "type": "array"
        },
        "region_id": {
          "description": "present when exactly one region resulted (HEW_API.md §6.1's example)",
          "type": "string"
        },
        "region_ids": {
          "items": {
            "type": "string"
          },
          "type": "array"
        },
        "sketch": {
          "type": "string"
        },
        "solid": {
          "description": "present when the edit's faces enclosed a space and became a solid in the same undo step: the first such solid; `grew` when the shape closed against an existing solid and that solid grew (its new id is `object_id`, carrying the old one's name and tags)",
          "properties": {
            "grew": {
              "type": "boolean"
            },
            "object_id": {
              "type": "string"
            }
          },
          "required": [
            "object_id",
            "grew"
          ],
          "type": "object"
        }
      },
      "required": [
        "sketch",
        "region_ids"
      ],
      "type": "object"
    },
    {
      "description": "on-face drawing (plane spec {\"face\": <locator>}) draws through the drafting engine instead of creating a sketch region; `units` lists the plane units the draw touched; mints transaction-scoped face tokens \"a\"/\"b\" naming the faces either side of the path's last cut — for a single cut, the two faces it produced (HEW_API.md §5.2/§5.4) when the draw produced a face",
      "properties": {
        "faces_closed": {
          "description": "present when the edit closed a face on another plane (a loop on one plane is a face, whichever sketches hold its lines): the sketches that now hold such a face; a face a solid consumed in the same step is not listed",
          "items": {
            "type": "string"
          },
          "type": "array"
        },
        "object_id": {
          "type": "string"
        },
        "solid": {
          "description": "present when the edit's faces enclosed a space and became a solid in the same undo step: the first such solid; `grew` when the shape closed against an existing solid and that solid grew (its new id is `object_id`, carrying the old one's name and tags)",
          "properties": {
            "grew": {
              "type": "boolean"
            },
            "object_id": {
              "type": "string"
            }
          },
          "required": [
            "object_id",
            "grew"
          ],
          "type": "object"
        },
        "units": {
          "description": "the plane units the call touched: every drawing edge lying along what was drawn, then every region whose boundary carries it",
          "items": {
            "properties": {
              "detached": {
                "description": "true on a free store that is a detached sketch; absent otherwise",
                "type": "boolean"
              },
              "key": {
                "description": "edg_<hex16> or rgn_<hex16>, as hew.sketch.units lists them",
                "type": "string"
              },
              "kind": {
                "enum": [
                  "edge",
                  "region"
                ],
                "type": "string"
              },
              "object_id": {
                "description": "the owning solid, for topology and owned",
                "type": "string"
              },
              "sketch_id": {
                "description": "the sketch holding the drawing, for owned and free when it has one",
                "type": "string"
              },
              "store": {
                "description": "topology: the solid's own face structure; owned: drawing kept on the solid's face; free: drawing over no face",
                "enum": [
                  "topology",
                  "owned",
                  "free"
                ],
                "type": "string"
              }
            },
            "required": [
              "kind",
              "key",
              "store"
            ],
            "type": "object"
          },
          "type": "array"
        }
      },
      "required": [
        "object_id",
        "units"
      ],
      "type": "object"
    }
  ]
}
```

**Refusals:**

- `point_off_plane` — That point isn't on the drawing surface. Send a point that lies on the sketch's plane or face.
- `degenerate_segment` — The line's two ends are the same point. Send two different points.
- `unknown_sketch` — That sketch is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `endpoint_near_miss`
- `unknown_entity`
- `locator_missed`
- `ambiguous_locator`
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_face` — That face is no longer there. The model changed since it was read. Query the object's faces again and pick a current one.
- `point_not_on_face` — Part of the line leaves the face. Keep every point on the face being split.
- `would_corrupt` — That edit would damage the surrounding geometry, so it was refused. Adjust the shape slightly and try again.
- `unexpected_region_count`
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.sketch.draw_polygon`

- **Version:** 1
- **Tier:** Required
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Draw a regular N-gon on a plane spec. On a face of a locked Object the shape is drawn detached, as if `detached: true`.

**Params schema:**

```json
{
  "properties": {
    "center": {
      "oneOf": [
        {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        },
        {
          "description": "a derived-point locator (HEW_API.md §5.3)",
          "type": "object"
        }
      ]
    },
    "detached": {
      "description": "keep the shape detached: it joins no face or drawing on its plane, and extruding it always makes a new Object; default false. Refused (invalid params) with a {sketch} plane spec, whose own flag decides",
      "type": "boolean"
    },
    "expect": {
      "description": "refuse unexpected_region_count, drawing nothing, unless the result would list exactly one region. Invalid for a draw on a face, which lists none; a detached draw is counted.",
      "enum": [
        "one_region"
      ],
      "type": "string"
    },
    "plane": {
      "description": "HEW_API.md §7 plane spec: {ground:true} | {origin,normal[,x_axis]} | {face:<locator>} | {sketch:<id>}",
      "type": "object"
    },
    "radius": {
      "exclusiveMinimum": 0,
      "type": "number"
    },
    "sides": {
      "maximum": 120,
      "minimum": 3,
      "type": "integer"
    }
  },
  "required": [
    "plane",
    "center",
    "radius",
    "sides"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "oneOf": [
    {
      "description": "drawing on the ground, a new plane, or into a sketch; also every `detached: true` draw, which makes one new detached sketch whatever the plane spec, and every draw on a face of a locked Object",
      "properties": {
        "curve_id": {
          "description": "present when this command began a curve chain",
          "type": "string"
        },
        "faces_closed": {
          "description": "present when the edit closed a face on another plane (a loop on one plane is a face, whichever sketches hold its lines): the sketches that now hold such a face; a face a solid consumed in the same step is not listed",
          "items": {
            "type": "string"
          },
          "type": "array"
        },
        "region_id": {
          "description": "present when exactly one region resulted (HEW_API.md §6.1's example)",
          "type": "string"
        },
        "region_ids": {
          "items": {
            "type": "string"
          },
          "type": "array"
        },
        "sketch": {
          "type": "string"
        },
        "solid": {
          "description": "present when the edit's faces enclosed a space and became a solid in the same undo step: the first such solid; `grew` when the shape closed against an existing solid and that solid grew (its new id is `object_id`, carrying the old one's name and tags)",
          "properties": {
            "grew": {
              "type": "boolean"
            },
            "object_id": {
              "type": "string"
            }
          },
          "required": [
            "object_id",
            "grew"
          ],
          "type": "object"
        }
      },
      "required": [
        "sketch",
        "region_ids"
      ],
      "type": "object"
    },
    {
      "description": "on-face drawing (plane spec {\"face\": <locator>}) draws through the drafting engine instead of creating a sketch region; `units` lists the plane units the draw touched; mints transaction-scoped face tokens \"face\" (the new sub-face) and \"parent\" (the reshaped parent, now carrying the loop as a hole) (HEW_API.md §5.2/§5.4) when the draw produced a face",
      "properties": {
        "faces_closed": {
          "description": "present when the edit closed a face on another plane (a loop on one plane is a face, whichever sketches hold its lines): the sketches that now hold such a face; a face a solid consumed in the same step is not listed",
          "items": {
            "type": "string"
          },
          "type": "array"
        },
        "object_id": {
          "type": "string"
        },
        "solid": {
          "description": "present when the edit's faces enclosed a space and became a solid in the same undo step: the first such solid; `grew` when the shape closed against an existing solid and that solid grew (its new id is `object_id`, carrying the old one's name and tags)",
          "properties": {
            "grew": {
              "type": "boolean"
            },
            "object_id": {
              "type": "string"
            }
          },
          "required": [
            "object_id",
            "grew"
          ],
          "type": "object"
        },
        "units": {
          "description": "the plane units the call touched: every drawing edge lying along what was drawn, then every region whose boundary carries it",
          "items": {
            "properties": {
              "detached": {
                "description": "true on a free store that is a detached sketch; absent otherwise",
                "type": "boolean"
              },
              "key": {
                "description": "edg_<hex16> or rgn_<hex16>, as hew.sketch.units lists them",
                "type": "string"
              },
              "kind": {
                "enum": [
                  "edge",
                  "region"
                ],
                "type": "string"
              },
              "object_id": {
                "description": "the owning solid, for topology and owned",
                "type": "string"
              },
              "sketch_id": {
                "description": "the sketch holding the drawing, for owned and free when it has one",
                "type": "string"
              },
              "store": {
                "description": "topology: the solid's own face structure; owned: drawing kept on the solid's face; free: drawing over no face",
                "enum": [
                  "topology",
                  "owned",
                  "free"
                ],
                "type": "string"
              }
            },
            "required": [
              "kind",
              "key",
              "store"
            ],
            "type": "object"
          },
          "type": "array"
        }
      },
      "required": [
        "object_id",
        "units"
      ],
      "type": "object"
    }
  ]
}
```

**Refusals:**

- `point_off_plane` — That point isn't on the drawing surface. Send a point that lies on the sketch's plane or face.
- `degenerate_curve` — That circle or arc is too small to keep. Send a larger radius.
- `degenerate_segment` — The line's two ends are the same point. Send two different points.
- `unknown_sketch` — That sketch is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_entity`
- `locator_missed`
- `ambiguous_locator`
- `sides_above_cap`
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_face` — That face is no longer there. The model changed since it was read. Query the object's faces again and pick a current one.
- `point_not_on_face` — Part of the line leaves the face. Keep every point on the face being split.
- `would_corrupt` — That edit would damage the surrounding geometry, so it was refused. Adjust the shape slightly and try again.
- `unexpected_region_count`
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.sketch.draw_rect`

- **Version:** 1
- **Tier:** Required
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Draw an axis-aligned rectangle on a plane spec. On a face of a locked Object the shape is drawn detached, as if `detached: true`.

**Params schema:**

```json
{
  "properties": {
    "corner_a": {
      "oneOf": [
        {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        },
        {
          "description": "a derived-point locator (HEW_API.md §5.3)",
          "type": "object"
        }
      ]
    },
    "corner_b": {
      "oneOf": [
        {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        },
        {
          "description": "a derived-point locator (HEW_API.md §5.3)",
          "type": "object"
        }
      ]
    },
    "detached": {
      "description": "keep the shape detached: it joins no face or drawing on its plane, and extruding it always makes a new Object; default false. Refused (invalid params) with a {sketch} plane spec, whose own flag decides",
      "type": "boolean"
    },
    "expect": {
      "description": "refuse unexpected_region_count, drawing nothing, unless the result would list exactly one region. Invalid for a draw on a face, which lists none; a detached draw is counted.",
      "enum": [
        "one_region"
      ],
      "type": "string"
    },
    "plane": {
      "description": "HEW_API.md §7 plane spec: {ground:true} | {origin,normal[,x_axis]} | {face:<locator>} | {sketch:<id>}",
      "type": "object"
    }
  },
  "required": [
    "plane",
    "corner_a",
    "corner_b"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "oneOf": [
    {
      "description": "drawing on the ground, a new plane, or into a sketch; also every `detached: true` draw, which makes one new detached sketch whatever the plane spec, and every draw on a face of a locked Object",
      "properties": {
        "curve_id": {
          "description": "present when this command began a curve chain",
          "type": "string"
        },
        "faces_closed": {
          "description": "present when the edit closed a face on another plane (a loop on one plane is a face, whichever sketches hold its lines): the sketches that now hold such a face; a face a solid consumed in the same step is not listed",
          "items": {
            "type": "string"
          },
          "type": "array"
        },
        "region_id": {
          "description": "present when exactly one region resulted (HEW_API.md §6.1's example)",
          "type": "string"
        },
        "region_ids": {
          "items": {
            "type": "string"
          },
          "type": "array"
        },
        "sketch": {
          "type": "string"
        },
        "solid": {
          "description": "present when the edit's faces enclosed a space and became a solid in the same undo step: the first such solid; `grew` when the shape closed against an existing solid and that solid grew (its new id is `object_id`, carrying the old one's name and tags)",
          "properties": {
            "grew": {
              "type": "boolean"
            },
            "object_id": {
              "type": "string"
            }
          },
          "required": [
            "object_id",
            "grew"
          ],
          "type": "object"
        }
      },
      "required": [
        "sketch",
        "region_ids"
      ],
      "type": "object"
    },
    {
      "description": "on-face drawing (plane spec {\"face\": <locator>}) draws through the drafting engine instead of creating a sketch region; `units` lists the plane units the draw touched; mints transaction-scoped face tokens \"face\" (the new sub-face) and \"parent\" (the reshaped parent, now carrying the loop as a hole) (HEW_API.md §5.2/§5.4) when the draw produced a face",
      "properties": {
        "faces_closed": {
          "description": "present when the edit closed a face on another plane (a loop on one plane is a face, whichever sketches hold its lines): the sketches that now hold such a face; a face a solid consumed in the same step is not listed",
          "items": {
            "type": "string"
          },
          "type": "array"
        },
        "object_id": {
          "type": "string"
        },
        "solid": {
          "description": "present when the edit's faces enclosed a space and became a solid in the same undo step: the first such solid; `grew` when the shape closed against an existing solid and that solid grew (its new id is `object_id`, carrying the old one's name and tags)",
          "properties": {
            "grew": {
              "type": "boolean"
            },
            "object_id": {
              "type": "string"
            }
          },
          "required": [
            "object_id",
            "grew"
          ],
          "type": "object"
        },
        "units": {
          "description": "the plane units the call touched: every drawing edge lying along what was drawn, then every region whose boundary carries it",
          "items": {
            "properties": {
              "detached": {
                "description": "true on a free store that is a detached sketch; absent otherwise",
                "type": "boolean"
              },
              "key": {
                "description": "edg_<hex16> or rgn_<hex16>, as hew.sketch.units lists them",
                "type": "string"
              },
              "kind": {
                "enum": [
                  "edge",
                  "region"
                ],
                "type": "string"
              },
              "object_id": {
                "description": "the owning solid, for topology and owned",
                "type": "string"
              },
              "sketch_id": {
                "description": "the sketch holding the drawing, for owned and free when it has one",
                "type": "string"
              },
              "store": {
                "description": "topology: the solid's own face structure; owned: drawing kept on the solid's face; free: drawing over no face",
                "enum": [
                  "topology",
                  "owned",
                  "free"
                ],
                "type": "string"
              }
            },
            "required": [
              "kind",
              "key",
              "store"
            ],
            "type": "object"
          },
          "type": "array"
        }
      },
      "required": [
        "object_id",
        "units"
      ],
      "type": "object"
    }
  ]
}
```

**Refusals:**

- `point_off_plane` — That point isn't on the drawing surface. Send a point that lies on the sketch's plane or face.
- `degenerate_segment` — The line's two ends are the same point. Send two different points.
- `unknown_sketch` — That sketch is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_entity`
- `locator_missed`
- `ambiguous_locator`
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_face` — That face is no longer there. The model changed since it was read. Query the object's faces again and pick a current one.
- `point_not_on_face` — Part of the line leaves the face. Keep every point on the face being split.
- `would_corrupt` — That edit would damage the surrounding geometry, so it was refused. Adjust the shape slightly and try again.
- `unexpected_region_count`
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.sketch.move`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Move drawing units (islands, edges, circles, regions) on a plane by an offset.

**Params schema:**

```json
{
  "properties": {
    "offset": {
      "description": "translation [x, y, z] in meters; must stay in the plane",
      "items": {
        "type": "number"
      },
      "maxItems": 3,
      "minItems": 3,
      "type": "array"
    },
    "plane": {
      "description": "HEW_API.md §7 plane spec: {ground:true} | {origin,normal[,x_axis]} | {face:<locator>} | {sketch:<id>}",
      "type": "object"
    },
    "units": {
      "description": "unit keys from hew.sketch.units: isl_<hex16> (an island: all its edges), edg_<hex16> (one edge), crv_<hex16> (every facet of one circle), rgn_<hex16> (a region's ring edges that are drawing edges)",
      "items": {
        "type": "string"
      },
      "minItems": 1,
      "type": "array"
    }
  },
  "required": [
    "plane",
    "units",
    "offset"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "description": "the plane units the edit made (new keys after the edit); empty for delete",
  "properties": {
    "faces_closed": {
      "description": "present when the edit closed a face on another plane (a loop on one plane is a face, whichever sketches hold its lines): the sketches that now hold such a face; a face a solid consumed in the same step is not listed",
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "solid": {
      "description": "present when the edit's faces enclosed a space and became a solid in the same undo step: the first such solid; `grew` when the shape closed against an existing solid and that solid grew (its new id is `object_id`, carrying the old one's name and tags)",
      "properties": {
        "grew": {
          "type": "boolean"
        },
        "object_id": {
          "type": "string"
        }
      },
      "required": [
        "object_id",
        "grew"
      ],
      "type": "object"
    },
    "units": {
      "description": "the plane units the call touched: every drawing edge lying along what was drawn, then every region whose boundary carries it",
      "items": {
        "properties": {
          "detached": {
            "description": "true on a free store that is a detached sketch; absent otherwise",
            "type": "boolean"
          },
          "key": {
            "description": "edg_<hex16> or rgn_<hex16>, as hew.sketch.units lists them",
            "type": "string"
          },
          "kind": {
            "enum": [
              "edge",
              "region"
            ],
            "type": "string"
          },
          "object_id": {
            "description": "the owning solid, for topology and owned",
            "type": "string"
          },
          "sketch_id": {
            "description": "the sketch holding the drawing, for owned and free when it has one",
            "type": "string"
          },
          "store": {
            "description": "topology: the solid's own face structure; owned: drawing kept on the solid's face; free: drawing over no face",
            "enum": [
              "topology",
              "owned",
              "free"
            ],
            "type": "string"
          }
        },
        "required": [
          "kind",
          "key",
          "store"
        ],
        "type": "object"
      },
      "type": "array"
    }
  },
  "required": [
    "units"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_unit`
- `draft_boundary_edge_touched` — A solid's own edges can't be moved or erased by drawing. Push/Pull or a boolean changes the solid itself.
- `unknown_sketch` — That sketch is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_entity`
- `locator_missed`
- `ambiguous_locator`
- `point_off_plane` — That point isn't on the drawing surface. Send a point that lies on the sketch's plane or face.
- `degenerate_segment` — The line's two ends are the same point. Send two different points.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.sketch.offset`

- **Version:** 1
- **Tier:** Required
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Offset a region boundary within its sketch, or a face or plane region by its unit key.

**Params schema:**

```json
{
  "properties": {
    "distance": {
      "description": "positive grows the material, negative shrinks it",
      "type": "number"
    },
    "plane": {
      "description": "HEW_API.md §7 plane spec: {ground:true} | {origin,normal[,x_axis]} | {face:<locator>} | {sketch:<id>}",
      "type": "object"
    },
    "region": {
      "description": "a sketch region id; with `plane`, a region unit key rgn_<hex16> from hew.sketch.units (a face or plane region)",
      "type": "string"
    }
  },
  "required": [
    "region",
    "distance"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "oneOf": [
    {
      "properties": {
        "curve_ids": {
          "items": {
            "type": "string"
          },
          "type": "array"
        },
        "region_id": {
          "description": "present when exactly one region resulted",
          "type": "string"
        },
        "region_ids": {
          "items": {
            "type": "string"
          },
          "type": "array"
        },
        "sketch": {
          "type": "string"
        }
      },
      "required": [
        "sketch",
        "region_ids",
        "curve_ids"
      ],
      "type": "object"
    },
    {
      "description": "the unit-key form (`plane` given): the plane units the offset made",
      "properties": {
        "faces_closed": {
          "description": "present when the edit closed a face on another plane (a loop on one plane is a face, whichever sketches hold its lines): the sketches that now hold such a face; a face a solid consumed in the same step is not listed",
          "items": {
            "type": "string"
          },
          "type": "array"
        },
        "solid": {
          "description": "present when the edit's faces enclosed a space and became a solid in the same undo step: the first such solid; `grew` when the shape closed against an existing solid and that solid grew (its new id is `object_id`, carrying the old one's name and tags)",
          "properties": {
            "grew": {
              "type": "boolean"
            },
            "object_id": {
              "type": "string"
            }
          },
          "required": [
            "object_id",
            "grew"
          ],
          "type": "object"
        },
        "units": {
          "description": "the plane units the call touched: every drawing edge lying along what was drawn, then every region whose boundary carries it",
          "items": {
            "properties": {
              "detached": {
                "description": "true on a free store that is a detached sketch; absent otherwise",
                "type": "boolean"
              },
              "key": {
                "description": "edg_<hex16> or rgn_<hex16>, as hew.sketch.units lists them",
                "type": "string"
              },
              "kind": {
                "enum": [
                  "edge",
                  "region"
                ],
                "type": "string"
              },
              "object_id": {
                "description": "the owning solid, for topology and owned",
                "type": "string"
              },
              "sketch_id": {
                "description": "the sketch holding the drawing, for owned and free when it has one",
                "type": "string"
              },
              "store": {
                "description": "topology: the solid's own face structure; owned: drawing kept on the solid's face; free: drawing over no face",
                "enum": [
                  "topology",
                  "owned",
                  "free"
                ],
                "type": "string"
              }
            },
            "required": [
              "kind",
              "key",
              "store"
            ],
            "type": "object"
          },
          "type": "array"
        }
      },
      "required": [
        "units"
      ],
      "type": "object"
    }
  ]
}
```

**Refusals:**

- `unknown_region` — That profile is no longer there. The model changed since its id was read. Query the sketch's regions again and use a current id.
- `malformed_region` — This profile's outline couldn't be traced. Redraw the shape; if it keeps failing, use Report Bug.
- `offset_too_small` — That offset distance is too small to make a new boundary. Send a larger distance.
- `offset_collapsed` — The shape can't absorb that offset — its boundary would collapse, cross itself, or spike out of a sharp corner. Try a smaller distance, or soften the sharpest corner.
- `unknown_sketch` — That sketch is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_entity`
- `unknown_unit`
- `draft_boundary_edge_touched` — A solid's own edges can't be moved or erased by drawing. Push/Pull or a boolean changes the solid itself.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.sketch.rotate`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Rotate drawing units on a plane about the plane normal through a point.

**Params schema:**

```json
{
  "properties": {
    "angle": {
      "description": "radians, counter-clockwise seen from the plane normal side",
      "type": "number"
    },
    "axis_point": {
      "oneOf": [
        {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        },
        {
          "description": "a derived-point locator (HEW_API.md §5.3)",
          "type": "object"
        }
      ]
    },
    "plane": {
      "description": "HEW_API.md §7 plane spec: {ground:true} | {origin,normal[,x_axis]} | {face:<locator>} | {sketch:<id>}",
      "type": "object"
    },
    "units": {
      "description": "unit keys from hew.sketch.units: isl_<hex16> (an island: all its edges), edg_<hex16> (one edge), crv_<hex16> (every facet of one circle), rgn_<hex16> (a region's ring edges that are drawing edges)",
      "items": {
        "type": "string"
      },
      "minItems": 1,
      "type": "array"
    }
  },
  "required": [
    "plane",
    "units",
    "axis_point",
    "angle"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "description": "the plane units the edit made (new keys after the edit); empty for delete",
  "properties": {
    "faces_closed": {
      "description": "present when the edit closed a face on another plane (a loop on one plane is a face, whichever sketches hold its lines): the sketches that now hold such a face; a face a solid consumed in the same step is not listed",
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "solid": {
      "description": "present when the edit's faces enclosed a space and became a solid in the same undo step: the first such solid; `grew` when the shape closed against an existing solid and that solid grew (its new id is `object_id`, carrying the old one's name and tags)",
      "properties": {
        "grew": {
          "type": "boolean"
        },
        "object_id": {
          "type": "string"
        }
      },
      "required": [
        "object_id",
        "grew"
      ],
      "type": "object"
    },
    "units": {
      "description": "the plane units the call touched: every drawing edge lying along what was drawn, then every region whose boundary carries it",
      "items": {
        "properties": {
          "detached": {
            "description": "true on a free store that is a detached sketch; absent otherwise",
            "type": "boolean"
          },
          "key": {
            "description": "edg_<hex16> or rgn_<hex16>, as hew.sketch.units lists them",
            "type": "string"
          },
          "kind": {
            "enum": [
              "edge",
              "region"
            ],
            "type": "string"
          },
          "object_id": {
            "description": "the owning solid, for topology and owned",
            "type": "string"
          },
          "sketch_id": {
            "description": "the sketch holding the drawing, for owned and free when it has one",
            "type": "string"
          },
          "store": {
            "description": "topology: the solid's own face structure; owned: drawing kept on the solid's face; free: drawing over no face",
            "enum": [
              "topology",
              "owned",
              "free"
            ],
            "type": "string"
          }
        },
        "required": [
          "kind",
          "key",
          "store"
        ],
        "type": "object"
      },
      "type": "array"
    }
  },
  "required": [
    "units"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_unit`
- `draft_boundary_edge_touched` — A solid's own edges can't be moved or erased by drawing. Push/Pull or a boolean changes the solid itself.
- `unknown_sketch` — That sketch is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_entity`
- `locator_missed`
- `ambiguous_locator`
- `point_off_plane` — That point isn't on the drawing surface. Send a point that lies on the sketch's plane or face.
- `degenerate_segment` — The line's two ends are the same point. Send two different points.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.sketch.scale`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Scale drawing units on a plane about a center, uniformly or per axis.

**Params schema:**

```json
{
  "properties": {
    "center": {
      "oneOf": [
        {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        },
        {
          "description": "a derived-point locator (HEW_API.md §5.3)",
          "type": "object"
        }
      ]
    },
    "factor": {
      "description": "uniform scale; give this or `factors`",
      "type": "number"
    },
    "factors": {
      "description": "per-axis [sx, sy, sz] in world axes; must keep the drawing in its plane",
      "items": {
        "type": "number"
      },
      "maxItems": 3,
      "minItems": 3,
      "type": "array"
    },
    "plane": {
      "description": "HEW_API.md §7 plane spec: {ground:true} | {origin,normal[,x_axis]} | {face:<locator>} | {sketch:<id>}",
      "type": "object"
    },
    "units": {
      "description": "unit keys from hew.sketch.units: isl_<hex16> (an island: all its edges), edg_<hex16> (one edge), crv_<hex16> (every facet of one circle), rgn_<hex16> (a region's ring edges that are drawing edges)",
      "items": {
        "type": "string"
      },
      "minItems": 1,
      "type": "array"
    }
  },
  "required": [
    "plane",
    "units",
    "center"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "description": "the plane units the edit made (new keys after the edit); empty for delete",
  "properties": {
    "faces_closed": {
      "description": "present when the edit closed a face on another plane (a loop on one plane is a face, whichever sketches hold its lines): the sketches that now hold such a face; a face a solid consumed in the same step is not listed",
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "solid": {
      "description": "present when the edit's faces enclosed a space and became a solid in the same undo step: the first such solid; `grew` when the shape closed against an existing solid and that solid grew (its new id is `object_id`, carrying the old one's name and tags)",
      "properties": {
        "grew": {
          "type": "boolean"
        },
        "object_id": {
          "type": "string"
        }
      },
      "required": [
        "object_id",
        "grew"
      ],
      "type": "object"
    },
    "units": {
      "description": "the plane units the call touched: every drawing edge lying along what was drawn, then every region whose boundary carries it",
      "items": {
        "properties": {
          "detached": {
            "description": "true on a free store that is a detached sketch; absent otherwise",
            "type": "boolean"
          },
          "key": {
            "description": "edg_<hex16> or rgn_<hex16>, as hew.sketch.units lists them",
            "type": "string"
          },
          "kind": {
            "enum": [
              "edge",
              "region"
            ],
            "type": "string"
          },
          "object_id": {
            "description": "the owning solid, for topology and owned",
            "type": "string"
          },
          "sketch_id": {
            "description": "the sketch holding the drawing, for owned and free when it has one",
            "type": "string"
          },
          "store": {
            "description": "topology: the solid's own face structure; owned: drawing kept on the solid's face; free: drawing over no face",
            "enum": [
              "topology",
              "owned",
              "free"
            ],
            "type": "string"
          }
        },
        "required": [
          "kind",
          "key",
          "store"
        ],
        "type": "object"
      },
      "type": "array"
    }
  },
  "required": [
    "units"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_unit`
- `draft_boundary_edge_touched` — A solid's own edges can't be moved or erased by drawing. Push/Pull or a boolean changes the solid itself.
- `unknown_sketch` — That sketch is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_entity`
- `locator_missed`
- `ambiguous_locator`
- `point_off_plane` — That point isn't on the drawing surface. Send a point that lies on the sketch's plane or face.
- `degenerate_segment` — The line's two ends are the same point. Send two different points.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.sketch.units`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** kernel
- **Permission:** model.read

List a plane's drawing as units: islands of edges (with where each is stored) and regions.

**Params schema:**

```json
{
  "properties": {
    "plane": {
      "description": "HEW_API.md §7 plane spec: {ground:true} | {origin,normal[,x_axis]} | {face:<locator>} | {sketch:<id>}. A plane or face spec lists the plane's arrangement, which no detached sketch joins; {sketch:<id>} on a detached sketch lists exactly that sketch",
      "type": "object"
    }
  },
  "required": [
    "plane"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "regions": {
      "items": {
        "properties": {
          "extrudable": {
            "description": "true when the region lies over no face and hew.solid.extrude takes it as a new Object",
            "type": "boolean"
          },
          "face": {
            "description": "a face locator ({object, at}) for the region when it IS a face of that solid — pass it to hew.solid.push_pull",
            "type": "object"
          },
          "holes": {
            "items": {
              "items": {
                "items": {
                  "type": "number"
                },
                "maxItems": 3,
                "minItems": 3,
                "type": "array"
              },
              "type": "array"
            },
            "type": "array"
          },
          "key": {
            "description": "rgn_<hex16>",
            "type": "string"
          },
          "object_id": {
            "description": "the solid under the region, when one is",
            "type": "string"
          },
          "outer": {
            "items": {
              "items": {
                "type": "number"
              },
              "maxItems": 3,
              "minItems": 3,
              "type": "array"
            },
            "type": "array"
          }
        },
        "required": [
          "key",
          "outer",
          "holes",
          "extrudable"
        ],
        "type": "object"
      },
      "type": "array"
    },
    "units": {
      "items": {
        "properties": {
          "edges": {
            "items": {
              "properties": {
                "a": {
                  "items": {
                    "type": "number"
                  },
                  "maxItems": 3,
                  "minItems": 3,
                  "type": "array"
                },
                "b": {
                  "items": {
                    "type": "number"
                  },
                  "maxItems": 3,
                  "minItems": 3,
                  "type": "array"
                },
                "curve": {
                  "description": "present when the edge is a facet of an analytic circle",
                  "properties": {
                    "center": {
                      "items": {
                        "type": "number"
                      },
                      "maxItems": 3,
                      "minItems": 3,
                      "type": "array"
                    },
                    "key": {
                      "description": "crv_<hex16>",
                      "type": "string"
                    },
                    "radius": {
                      "type": "number"
                    }
                  },
                  "type": "object"
                },
                "detached": {
                  "description": "true on a free store that is a detached sketch (listed only by a {sketch} plane spec naming it); absent otherwise",
                  "type": "boolean"
                },
                "key": {
                  "description": "edg_<hex16>",
                  "type": "string"
                },
                "object_id": {
                  "type": "string"
                },
                "sketch_id": {
                  "type": "string"
                },
                "store": {
                  "enum": [
                    "topology",
                    "owned",
                    "free"
                  ],
                  "type": "string"
                }
              },
              "required": [
                "key",
                "a",
                "b",
                "store"
              ],
              "type": "object"
            },
            "type": "array"
          },
          "key": {
            "description": "isl_<hex16>",
            "type": "string"
          }
        },
        "required": [
          "key",
          "edges"
        ],
        "type": "object"
      },
      "type": "array"
    }
  },
  "required": [
    "units",
    "regions"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_sketch` — That sketch is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_entity`
- `locator_missed`
- `ambiguous_locator`

## hew.solid

### `hew.solid.bake`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Replace a smoothed object's cage with its Smooth surface and clear the level.

> **Preview.** Part of the preview feature Smooth (`smooth`). Only a preview build serves it; a production build leaves it out of every listing and refuses it with `preview_only`.

**Params schema:**

```json
{
  "properties": {
    "id": {
      "description": "The same as `object`; give one of the two, not both.",
      "type": "string"
    },
    "object": {
      "description": "an object id",
      "type": "string"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "object_id": {
      "type": "string"
    }
  },
  "required": [
    "object_id"
  ],
  "type": "object"
}
```

**Refusals:**

- `amount_out_of_range` — That amount is out of range.
- `smooth_too_dense` — This shape is too dense for that Smooth level. Try a lower level, or simplify the shape first.
- `shape_degenerate` — That change didn't produce a valid solid. The model is unchanged.
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_entity`
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.solid.cap`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Close an open object's flat openings with faces; an object closed all round becomes a solid.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "id": {
      "description": "The same as `object`; give one of the two, not both.",
      "type": "string"
    },
    "object": {
      "description": "obj_ id (a world object or a component member)",
      "type": "string"
    },
    "rims": {
      "description": "indices into the object's hew.doc.health rims; omitted = every cappable rim (when none is, all of them, so the refusal says why)",
      "items": {
        "minimum": 0,
        "type": "integer"
      },
      "type": "array"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "closed": {
      "description": "the object is now a solid",
      "type": "boolean"
    },
    "faces": {
      "description": "faces added (face tokens cap.1, cap.2, ... in a transaction)",
      "type": "integer"
    },
    "object_id": {
      "type": "string"
    },
    "reversed": {
      "description": "an island the caps closed was inside out, so that island's faces were turned over (a cavity inside another island is left as is)",
      "type": "boolean"
    }
  },
  "required": [
    "object_id",
    "faces",
    "closed",
    "reversed"
  ],
  "type": "object"
}
```

**Refusals:**

- `object_is_solid` — This is already solid, so there's nothing to close. Use Push/Pull to change its shape.
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_entity`
- `explode_session_scope` — That isn't available while a group or component is open for editing. Exit it first, then try again.
- `invalid` — Hew couldn't make this change without damaging the object, so nothing changed. Please send the file with Help ▸ Report Bug.
- `unknown_rim` — That opening is already closed. Check the list again for what is left.
- `rim_not_planar` — This opening isn't flat, so one face can't close it. Mend in Model Health can fill small ones; otherwise draw faces across it by hand.
- `rim_self_intersecting` — The edge of this opening crosses itself, so one face can't close it. Draw faces across it by hand.
- `cap_would_be_coplanar` — This is a flat panel, not an open shape. Keep it as a panel, or add thickness to make it solid.
- `non_manifold_rim` — The edges around this opening branch off in more than one direction, so Hew can't tell where a face goes. Fix those edges by hand first.
- `caps_overlap` — A face here would overlap another part of this object. Close all of the object's openings together, or draw faces across this one by hand.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.solid.chamfer`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Chamfer the edges of a solid, or chamfer a 2D corner, as the Fillet tool's Chamfer mode does.

> **Preview.** Part of the preview feature Fillet and Chamfer (`fillet`). Only a preview build serves it; a production build leaves it out of every listing and refuses it with `preview_only`.

**Params schema:**

```json
{
  "description": "give edges or corner, and distance, distances, or distance with angle; a corner takes only distance or distances",
  "properties": {
    "angle": {
      "description": "radians measured from the primary face; with `distance`",
      "type": "number"
    },
    "corner": {
      "description": "a 2D corner instead of solid edges: {sketch: <sketch id>, at: [x,y,z]} for a drawn corner, or {face: <face locator>, at: [x,y,z]} for a corner of a shape drawn on a face",
      "properties": {
        "at": {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        },
        "face": {
          "type": "object"
        },
        "sketch": {
          "type": "string"
        }
      },
      "required": [
        "at"
      ],
      "type": "object"
    },
    "corners": {
      "description": "three-way corners; default \"mitered\"",
      "enum": [
        "mitered",
        "flat"
      ],
      "type": "string"
    },
    "distance": {
      "description": "meters on both faces, or on the primary face when `angle` is given",
      "exclusiveMinimum": 0,
      "type": "number"
    },
    "distances": {
      "description": "[a, b] meters: a on the primary face, b on the other",
      "items": {
        "type": "number"
      },
      "maxItems": 2,
      "minItems": 2,
      "type": "array"
    },
    "edges": {
      "description": "solid edges to blend, all on one object",
      "items": {
        "description": "HEW_API.md §5.2 edge-set locator: {object, at}, {object, from, to}, {face: <face locator>}, {face, loop_near}, or {object, all: true}",
        "type": "object"
      },
      "minItems": 1,
      "type": "array"
    },
    "primary": {
      "description": "face locator of the face that takes `distances[0]` (or `distance` with `angle`)",
      "type": "object"
    },
    "propagate": {
      "description": "default \"tangent\": each located edge extends along the smooth chain a click on it would take; where that chain runs round the end of an earlier fillet and does not fit the size, it stops before that end",
      "enum": [
        "tangent",
        "none"
      ],
      "type": "string"
    },
    "stops": {
      "description": "meters left sharp at the start and end of the chain",
      "properties": {
        "end": {
          "type": "number"
        },
        "start": {
          "type": "number"
        }
      },
      "type": "object"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "description": "an edge blend answers object_id, blend_ids, faces and size (meters; null for a bullnose); a 2D corner answers sketch_id or object_id",
  "properties": {
    "blend_ids": {
      "items": {
        "type": "integer"
      },
      "type": "array"
    },
    "converted_blends": {
      "description": "ids of blends the command left as plain geometry, a resized blend that its own resize left plain included",
      "items": {
        "type": "integer"
      },
      "type": "array"
    },
    "extended_blends": {
      "description": "ids of blends the command grew past an exact pick onto an edge they did not have before (empty when none)",
      "items": {
        "type": "integer"
      },
      "type": "array"
    },
    "faces": {
      "description": "new blend faces",
      "type": "integer"
    },
    "object_id": {
      "type": "string"
    },
    "removed_blends": {
      "description": "ids of other blends the command removed",
      "items": {
        "type": "integer"
      },
      "type": "array"
    },
    "sketch_id": {
      "description": "a corner of a world sketch: the sketch",
      "type": "string"
    }
  },
  "type": "object"
}
```

**Refusals:**

- `radius_too_large` — That radius doesn't fit here. Try a smaller one.
- `profile_too_wide` — This profile is wider than the face it has to fit on. Try a smaller profile or a smaller size.
- `edge_is_smooth` — That edge is already smooth.
- `blend_needs_solid` — Fillet needs a solid. This object has gaps.
- `unsupported_vertex` — Can't blend this corner. Try these edges one at a time.
- `blend_faces_flush` — The two surfaces meet smoothly here, with no edge between them, as two pipes of the same size do. There's nothing to round, chamfer, or cove there. Make one part a little larger or smaller.
- `blend_degenerate` — That fillet didn't produce a valid solid. The model is unchanged.
- `unsupported_edge` — This edge can't be filleted yet.
- `obstructed` — The fillet would cut into other geometry.
- `segments_out_of_range` — Use between 2 and 96 segments.
- `non_uniform_instance` — Make this component unique, or reset its scale, to fillet it.
- `stop_out_of_range` — A stop or radius point has to sit on the edge, farther from its end than the radius.
- `corner_not_blendable` — Only a corner where two straight lines meet can be rounded.
- `corner_is_straight` — Those lines are in a straight line; there is no corner to round.
- `corner_radius_too_large` — The radius is too large for this corner. Try a smaller radius.
- `corner_leaves_face` — The rounded corner would run off the face. Draw the shape farther inside the face, or use a smaller radius.
- `edges_span_objects`
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_face` — That face is no longer there. The model changed since it was read. Query the object's faces again and pick a current one.
- `unknown_entity`
- `locator_missed`
- `ambiguous_locator`
- `angle_does_not_fit`
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.solid.deform`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Twist, bend or taper a solid along its bounding box, or bend it along a path, as the Deform tool does.

> **Preview.** Part of the preview feature Deform (`deform`). Only a preview build serves it; a production build leaves it out of every listing and refuses it with `preview_only`.

**Params schema:**

```json
{
  "properties": {
    "angle": {
      "description": "twist or bend, radians: |twist| ≤ 4π, |bend| ≤ 2π",
      "type": "number"
    },
    "base": {
      "description": "bend_to_path: the straight line mapped onto the path",
      "properties": {
        "from": {},
        "to": {}
      },
      "required": [
        "from",
        "to"
      ],
      "type": "object"
    },
    "end": {
      "allOf": [
        {
          "enum": [
            "+x",
            "-x",
            "+y",
            "-y",
            "+z",
            "-z"
          ],
          "type": "string"
        }
      ],
      "description": "the moving end of the object's world bounding box (twist, bend, taper); the opposite face stays fixed"
    },
    "id": {
      "description": "The same as `object`; give one of the two, not both.",
      "type": "string"
    },
    "mode": {
      "enum": [
        "twist",
        "bend",
        "taper",
        "bend_to_path"
      ],
      "type": "string"
    },
    "object": {
      "description": "a world object id",
      "type": "string"
    },
    "path": {
      "description": "bend_to_path: {\"curve\": <sketch curve id>} or {\"face\": <face locator>} (its boundary loop)"
    },
    "ratio": {
      "description": "taper: the moving end's scale",
      "exclusiveMinimum": 0,
      "type": "number"
    },
    "stations": {
      "description": "bands along the axis (twist/bend default one per 15°, at least 4; taper 1); the object is also cut through every vertex so no face spans one; for bend_to_path, bands per path segment (default 4)",
      "minimum": 1,
      "type": "integer"
    },
    "toward": {
      "allOf": [
        {
          "enum": [
            "+x",
            "-x",
            "+y",
            "-y",
            "+z",
            "-z"
          ],
          "type": "string"
        }
      ],
      "description": "bend only: the cross axis it bends toward; default the one closest to -z, or +x for a vertical axis"
    }
  },
  "required": [
    "mode"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "object_id": {
      "type": "string"
    }
  },
  "required": [
    "object_id"
  ],
  "type": "object"
}
```

**Refusals:**

- `self_intersecting` — The result would pass through itself.
- `shape_needs_solid` — This needs a solid. This object has gaps.
- `amount_out_of_range` — That amount is out of range.
- `shape_degenerate` — That change didn't produce a valid solid. The model is unchanged.
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_entity`
- `unknown_face` — That face is no longer there. The model changed since it was read. Query the object's faces again and pick a current one.
- `locator_missed`
- `ambiguous_locator`
- `follow_me_in_component_unsupported`
- `unimplemented`
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.solid.delete_faces`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Remove faces from an open object; islands cut loose become objects of their own. Solids refuse.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "faces": {
      "description": "faces of that object; omitted = every face, which deletes the object (a component member too, unless it is its component's last object: last_definition_member)",
      "items": {
        "description": "HEW_API.md §5.2 face locator: {object,at} | {object,ray} | {\"$face\":\"label#key\"}; with a path through a placement, at and ray are read in the leaf's frame (the definition's coordinates), not world coordinates",
        "type": "object"
      },
      "minItems": 1,
      "type": "array"
    },
    "id": {
      "description": "The same as `object`; give one of the two, not both.",
      "type": "string"
    },
    "object": {
      "type": "string"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "deleted": {
      "description": "every face went, so the object was deleted",
      "type": "boolean"
    },
    "object_id": {
      "type": "string"
    },
    "object_ids": {
      "description": "islands cut loose, now objects of their own",
      "items": {
        "type": "string"
      },
      "type": "array"
    }
  },
  "required": [
    "object_id",
    "deleted",
    "object_ids"
  ],
  "type": "object"
}
```

**Refusals:**

- `object_is_solid` — This is already solid, so there's nothing to close. Use Push/Pull to change its shape.
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_entity`
- `explode_session_scope` — That isn't available while a group or component is open for editing. Exit it first, then try again.
- `invalid` — Hew couldn't make this change without damaging the object, so nothing changed. Please send the file with Help ▸ Report Bug.
- `unknown_face` — That face is no longer there. The model changed since it was read. Query the object's faces again and pick a current one.
- `last_definition_member` — This is the component's only member — deleting it would leave every instance empty. Delete the instances instead, or add another member first.
- `locator_missed`
- `ambiguous_locator`
- `face_token_unknown`
- `face_token_stale`
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.solid.delete_imprint`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Kept for compatibility: delete a drawn shape (sub-face or chord island) back into its face; hew.sketch.delete is the general form.

**Params schema:**

```json
{
  "properties": {
    "imprint": {
      "description": "HEW_API.md §5.2 face locator ({object,at} | {object,ray} | {\"$face\":\"label#key\"}) naming a sub-face; {object,at} also picks a CHORD when the point lies on one of its lines (a chord is tried first, then the sub-face containing the point)",
      "type": "object"
    }
  },
  "required": [
    "imprint"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "object_id": {
      "type": "string"
    }
  },
  "required": [
    "object_id"
  ],
  "type": "object"
}
```

**Refusals:**

- `not_in_plane` — A shape on a face can only move within the face's plane. Slide, turn, or scale it on the face, or delete it and draw it again where you want it.
- `not_an_imprint`
- `draft_boundary_edge_touched` — A solid's own edges can't be moved or erased by drawing. Push/Pull or a boolean changes the solid itself.
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_entity`
- `locator_missed`
- `ambiguous_locator`
- `face_token_unknown`
- `face_token_stale`
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.solid.extrude`

- **Version:** 1
- **Tier:** Required
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Extrude a region into a new Object, consuming the profile, or an outline given inline into a new Object.

**Params schema:**

```json
{
  "properties": {
    "distance": {
      "type": "number"
    },
    "material": {
      "description": "painted on every node the result names, as hew.material.paint would (each Object of a group result), in the same undo step; null unpaints",
      "type": [
        "string",
        "null"
      ]
    },
    "name": {
      "description": "set on every node the result names, as hew.entity.rename would, in the same undo step",
      "type": "string"
    },
    "outline": {
      "description": "in place of `region` (exactly one of the two): {plane: {origin, normal}, loops: [[[x,y,z], ...], ...]} in world coordinates, the first loop the outer boundary, later loops holes, straight segments only. `distance` runs along the plane normal. The result is always one new Object: nothing is push/pulled or merged. `plane` does not go beside it",
      "type": "object"
    },
    "plane": {
      "description": "HEW_API.md §7 plane spec naming the drafting context a unit-key `region` belongs to. A region over no face extrudes as a new Object; a region that is a face of a solid push/pulls that face (result as hew.solid.push_pull); a region over a face that cannot hold it refuses region_not_pushable",
      "type": "object"
    },
    "region": {
      "description": "a sketch region id; with `plane`, a region unit key rgn_<hex16> from hew.sketch.units",
      "type": "string"
    },
    "tags": {
      "description": "tag paths put on every node the result names, each as hew.tag.assign would, in the same undo step",
      "items": {
        "items": {
          "type": "string"
        },
        "minItems": 1,
        "type": "array"
      },
      "type": "array"
    }
  },
  "required": [
    "distance"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "description": "mints face tokens \"base\", \"top\", \"side.<n>\" (boundary-loop order) — HEW_API.md §5.4's normative example — when a new Object results",
  "properties": {
    "object_id": {
      "type": "string"
    },
    "object_ids": {
      "description": "a through-cut's resulting pieces (unit-key form over a face, as hew.solid.push_pull)",
      "items": {
        "type": "string"
      },
      "type": "array"
    }
  },
  "type": "object"
}
```

**Refusals:**

- `distance_too_small` — That distance is too small to build anything. Send a larger distance.
- `degenerate_geometry` — This profile can't be extruded into a valid solid. Simplify the shape and try again.
- `unknown_region` — That profile is no longer there. The model changed since its id was read. Query the sketch's regions again and use a current id.
- `region_has_no_face` — This loop of lines has no face to push or pull. Draw over one of its lines with the Line tool to give it a face.
- `unknown_sketch` — That sketch is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_entity`
- `unknown_unit`
- `region_not_pushable` — That shape can't be pushed or pulled: part of it is drawn on the solid's face and part is loose, so the face can't hold it. Move the drawing clear of the edge, or push/pull the neighboring pieces instead.
- `region_touches_hole` — This shape touches another shape at a point, so it can't be pulled as one piece. Pull the shape inside it instead, or move them a hair apart.
- `unknown_material` — That material is no longer in the palette. Pick another swatch.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.solid.fillet`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Round, cove, bullnose or profile the edges of a solid, or round a 2D corner, as the Fillet tool does.

> **Preview.** Part of the preview feature Fillet and Chamfer (`fillet`). Only a preview build serves it; a production build leaves it out of every listing and refuses it with `preview_only`.

**Params schema:**

```json
{
  "description": "give edges or corner; a corner takes only radius, segments and profile \"round\"",
  "properties": {
    "corner": {
      "description": "a 2D corner instead of solid edges: {sketch: <sketch id>, at: [x,y,z]} for a drawn corner, or {face: <face locator>, at: [x,y,z]} for a corner of a shape drawn on a face",
      "properties": {
        "at": {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        },
        "face": {
          "type": "object"
        },
        "sketch": {
          "type": "string"
        }
      },
      "required": [
        "at"
      ],
      "type": "object"
    },
    "corners": {
      "description": "three-way corners; default \"rolled\"",
      "enum": [
        "rolled",
        "mitered"
      ],
      "type": "string"
    },
    "edges": {
      "description": "solid edges to blend, all on one object",
      "items": {
        "description": "HEW_API.md §5.2 edge-set locator: {object, at}, {object, from, to}, {face: <face locator>}, {face, loop_near}, or {object, all: true}",
        "type": "object"
      },
      "minItems": 1,
      "type": "array"
    },
    "handles": {
      "description": "round only: a radius at an arc length along the chain (variable radius)",
      "items": {
        "properties": {
          "at": {
            "type": "number"
          },
          "radius": {
            "type": "number"
          }
        },
        "required": [
          "at",
          "radius"
        ],
        "type": "object"
      },
      "type": "array"
    },
    "profile": {
      "description": "\"round\" (default), \"cove\", \"bullnose\", a built-in id such as \"builtin:ogee\", or a Library profile's id",
      "type": "string"
    },
    "propagate": {
      "description": "default \"tangent\": each located edge extends along the smooth chain a click on it would take; where that chain runs round the end of an earlier fillet and does not fit the size, it stops before that end",
      "enum": [
        "tangent",
        "none"
      ],
      "type": "string"
    },
    "radius": {
      "description": "meters; required except for a bullnose or a profile",
      "exclusiveMinimum": 0,
      "type": "number"
    },
    "segments": {
      "description": "facets across the arc: 2 to 96 for an edge round, cove or bullnose, 1 to 96 for a profile, up to 1024 for a 2D corner; default the drawing tools' count for the edge's turn at this radius",
      "maximum": 1024,
      "minimum": 1,
      "type": "integer"
    },
    "stops": {
      "description": "meters left sharp at the start and end of the chain",
      "properties": {
        "end": {
          "type": "number"
        },
        "start": {
          "type": "number"
        }
      },
      "type": "object"
    },
    "width": {
      "description": "profiles only, meters on the bearing face (replaces radius)",
      "exclusiveMinimum": 0,
      "type": "number"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "description": "an edge blend answers object_id, blend_ids, faces and size (meters; null for a bullnose); a 2D corner answers sketch_id or object_id",
  "properties": {
    "blend_ids": {
      "items": {
        "type": "integer"
      },
      "type": "array"
    },
    "converted_blends": {
      "description": "ids of blends the command left as plain geometry, a resized blend that its own resize left plain included",
      "items": {
        "type": "integer"
      },
      "type": "array"
    },
    "extended_blends": {
      "description": "ids of blends the command grew past an exact pick onto an edge they did not have before (empty when none)",
      "items": {
        "type": "integer"
      },
      "type": "array"
    },
    "faces": {
      "description": "new blend faces",
      "type": "integer"
    },
    "object_id": {
      "type": "string"
    },
    "removed_blends": {
      "description": "ids of other blends the command removed",
      "items": {
        "type": "integer"
      },
      "type": "array"
    },
    "sketch_id": {
      "description": "a corner of a world sketch: the sketch",
      "type": "string"
    }
  },
  "type": "object"
}
```

**Refusals:**

- `radius_too_large` — That radius doesn't fit here. Try a smaller one.
- `profile_too_wide` — This profile is wider than the face it has to fit on. Try a smaller profile or a smaller size.
- `edge_is_smooth` — That edge is already smooth.
- `blend_needs_solid` — Fillet needs a solid. This object has gaps.
- `unsupported_vertex` — Can't blend this corner. Try these edges one at a time.
- `blend_faces_flush` — The two surfaces meet smoothly here, with no edge between them, as two pipes of the same size do. There's nothing to round, chamfer, or cove there. Make one part a little larger or smaller.
- `blend_degenerate` — That fillet didn't produce a valid solid. The model is unchanged.
- `unsupported_edge` — This edge can't be filleted yet.
- `obstructed` — The fillet would cut into other geometry.
- `segments_out_of_range` — Use between 2 and 96 segments.
- `non_uniform_instance` — Make this component unique, or reset its scale, to fillet it.
- `stop_out_of_range` — A stop or radius point has to sit on the edge, farther from its end than the radius.
- `corner_not_blendable` — Only a corner where two straight lines meet can be rounded.
- `corner_is_straight` — Those lines are in a straight line; there is no corner to round.
- `corner_radius_too_large` — The radius is too large for this corner. Try a smaller radius.
- `corner_leaves_face` — The rounded corner would run off the face. Draw the shape farther inside the face, or use a smaller radius.
- `edges_span_objects`
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_face` — That face is no longer there. The model changed since it was read. Query the object's faces again and pick a current one.
- `unknown_entity`
- `locator_missed`
- `ambiguous_locator`
- `profile_needs_convex_edge` — A cove needs an outside edge.
- `bullnose_needs_parallel_sides` — A bullnose needs two parallel edges of one face.
- `invalid_profile` — This profile shape isn't valid. Redraw it as one open chain.
- `unknown_profile` — That profile isn't built in. Pick one from the profile list.
- `load_failed` — The Library item couldn't be read, so the part wasn't updated. The Library file may be damaged.
- `host_capability_missing`
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.solid.follow_me`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Sweep a profile along an edge-chain path, as the tool does.

> **Preview parameters:** `twist`, `end_scale`, `stations`, part of the preview feature Follow Me twist and scale (`follow-me-twist`). A production build leaves them out of the params schema and refuses them with `preview_only`.

**Params schema:**

```json
{
  "properties": {
    "end_scale": {
      "description": "scale of the end profile relative to the start (1 = none); open paths only",
      "exclusiveMinimum": 0,
      "type": "number"
    },
    "material": {
      "description": "painted on every node the result names, as hew.material.paint would (each Object of a group result), in the same undo step; null unpaints",
      "type": [
        "string",
        "null"
      ]
    },
    "name": {
      "description": "set on every node the result names, as hew.entity.rename would, in the same undo step",
      "type": "string"
    },
    "path": {
      "oneOf": [
        {
          "description": "Reserved: no kernel mapping yet — refuses unimplemented",
          "properties": {
            "edges": {
              "type": "array"
            }
          },
          "required": [
            "edges"
          ],
          "type": "object"
        },
        {
          "properties": {
            "face": {
              "description": "HEW_API.md §5.2 face locator: {object,at} | {object,ray} | {\"$face\":\"label#key\"}",
              "type": "object"
            }
          },
          "required": [
            "face"
          ],
          "type": "object"
        },
        {
          "properties": {
            "curve": {
              "type": "string"
            }
          },
          "required": [
            "curve"
          ],
          "type": "object"
        }
      ]
    },
    "profile": {
      "oneOf": [
        {
          "description": "a sketch region id",
          "type": "string"
        },
        {
          "properties": {
            "face": {
              "description": "HEW_API.md §5.2 face locator: {object,at} | {object,ray} | {\"$face\":\"label#key\"}",
              "type": "object"
            }
          },
          "required": [
            "face"
          ],
          "type": "object"
        }
      ]
    },
    "stations": {
      "description": "stations per path segment; default one per 15° of twist",
      "minimum": 1,
      "type": "integer"
    },
    "tags": {
      "description": "tag paths put on every node the result names, each as hew.tag.assign would, in the same undo step",
      "items": {
        "items": {
          "type": "string"
        },
        "minItems": 1,
        "type": "array"
      },
      "type": "array"
    },
    "twist": {
      "description": "total twist over the swept length, radians (right-hand rule about the path); open paths only",
      "type": "number"
    }
  },
  "required": [
    "profile",
    "path"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "object_id": {
      "type": "string"
    }
  },
  "required": [
    "object_id"
  ],
  "type": "object"
}
```

**Refusals:**

- `empty_path` — Follow Me needs a path. Send the line, curve, or face edges to follow, with at least two points on an open path or three on a closed one.
- `unknown_path_edge` — That path line is no longer there. The model changed since it was read. Query the model again and send a current edge.
- `path_branches` — The path forks — Follow Me needs one continuous run of lines. Select a single chain with no branches.
- `path_disconnected` — The path is in separate pieces. Select one connected run of lines.
- `path_segment_too_short` — Part of the path is too short to follow. Redraw the path without tiny segments.
- `profile_not_perpendicular` — Hew tries to stand the profile up automatically, but couldn't square it to the path here. Move the profile closer to where the sweep should start — on a drawn circle, near the rim, in line with the circle's center.
- `follow_me_in_component_unsupported`
- `path_detached_from_profile` — The path doesn't start on the profile's surface. Start the path at the profile — or, on a loop, cross the profile partway along a straight run, not at a corner.
- `path_reverses` — The path doubles back on itself — or turns nearly all the way around — so there is no clean corner to turn. Remove the reversal, or soften the corner.
- `path_too_tight` — The path turns tighter than the profile is wide, so the sweep would fold into itself. Use a smaller profile or gentler turns.
- `profile_too_wide_for_corner` — The profile is too wide to fit inside this corner, so the sweep would run into itself. Draw the profile at a corner of the path, square to the edge it starts along, and narrower than half the shortest side.
- `profile_crosses_axis` — This profile crosses the circle's center axis, so revolving it would lose the geometry on one side. Draw the profile entirely on one side of the axis instead.
- `partial_sweep_on_pole` — A partial sweep can't cut open this shape — its profile touches the turning axis, so the pole only exists in the full revolution. Sweep the whole path, or move the profile off the axis.
- `sweep_self_intersects` — Following this path would make the shape run into itself. Shorten the path or use a smaller profile.
- `sweep_degenerate` — This profile can't be swept along that path into a valid solid. Simplify the profile or the path and try again.
- `twist_needs_open_path` — Twist and end scale need an open path.
- `unknown_region` — That profile is no longer there. The model changed since its id was read. Query the sketch's regions again and use a current id.
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_face` — That face is no longer there. The model changed since it was read. Query the object's faces again and pick a current one.
- `unknown_entity`
- `locator_missed`
- `ambiguous_locator`
- `unimplemented`
- `unknown_material` — That material is no longer in the palette. Pick another swatch.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.solid.from_faces`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Make a solid from drawn faces that enclose a space (Make Solid on sketches), first filling the faces the named sketches' lines can close; a shape closed against a solid grows it.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "material": {
      "description": "painted on every node the result names, as hew.material.paint would (each Object of a group result), in the same undo step; null unpaints",
      "type": [
        "string",
        "null"
      ]
    },
    "name": {
      "description": "set on every node the result names, as hew.entity.rename would, in the same undo step",
      "type": "string"
    },
    "sketches": {
      "description": "skt_ ids of free sketches; their lines first fill every face they can close (as a draw would), then every face (faced region) they hold, and every face so filled, seeds the search, which gathers every face connected to one through shared edges (two faces with the same loop on one plane are one face: the ordinary one, else the earlier drawn)",
      "items": {
        "type": "string"
      },
      "minItems": 1,
      "type": "array"
    },
    "tags": {
      "description": "tag paths put on every node the result names, each as hew.tag.assign would, in the same undo step",
      "items": {
        "items": {
          "type": "string"
        },
        "minItems": 1,
        "type": "array"
      },
      "type": "array"
    }
  },
  "required": [
    "sketches"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "description": "the faces enclosed a space and became a solid, one undo step; the faces' sketches lose the consumed edges (an emptied sketch is deleted)",
  "properties": {
    "grew": {
      "description": "the shape closed against an existing solid, which grew into object_id (carrying its name and tags)",
      "type": "boolean"
    },
    "object_id": {
      "description": "the first solid made",
      "type": "string"
    }
  },
  "required": [
    "object_id",
    "grew"
  ],
  "type": "object"
}
```

**Refusals:**

- `faces_not_closed`
- `loop_not_planar`
- `faces_not_solid`
- `unknown_entity`
- `unknown_material` — That material is no longer in the palette. Pick another swatch.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.solid.imprints`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** kernel
- **Permission:** model.read

Kept for compatibility: list an object's drawn shapes (sub-faces and chords) per drawing plane; hew.sketch.units is the general form.

**Params schema:**

```json
{
  "properties": {
    "id": {
      "description": "The same as `object`; give one of the two, not both.",
      "type": "string"
    },
    "object": {
      "type": "string"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "curve_units": {
      "description": "drawn circles and arcs (whole or cut by other drawing into several runs) on the object's drawing planes: each {closed, curve: {center, radius}, runs: [{at, path}]}, a run that is a chord above carrying that chord's at locator — the whole drawn curve, a circle when closed, else an arc",
      "items": {
        "properties": {
          "closed": {
            "type": "boolean"
          },
          "curve": {
            "type": "object"
          },
          "runs": {
            "items": {
              "type": "object"
            },
            "type": "array"
          }
        },
        "required": [
          "closed",
          "curve",
          "runs"
        ],
        "type": "object"
      },
      "type": "array"
    },
    "imprints": {
      "items": {
        "properties": {
          "at": {
            "description": "sub_face: an interior point clear of any nested sub-face; chord: the midpoint of the run's first segment — the locator to pass to move_imprint/rotate_imprint/scale_imprint/delete_imprint",
            "items": {
              "type": "number"
            },
            "maxItems": 3,
            "minItems": 3,
            "type": "array"
          },
          "curve": {
            "description": "sub_face only: {center, radius} when the whole loop is one drawn circle, else null"
          },
          "curves": {
            "description": "per edge of the loop (sub_face) or run (chord), in order: {center, radius} when that edge is a facet of a drawn circle or arc, else null — a pie, segment, or edge-to-edge arc reports its arc here",
            "type": "array"
          },
          "holes": {
            "description": "sub_face only: the hole loops' positions",
            "items": {
              "type": "array"
            },
            "type": "array"
          },
          "kind": {
            "enum": [
              "sub_face",
              "chord"
            ],
            "type": "string"
          },
          "loop": {
            "description": "sub_face only: the outer loop's positions, cycle order",
            "items": {
              "type": "array"
            },
            "type": "array"
          },
          "nested": {
            "description": "sub_face only: count of sub-faces lying inside this one",
            "type": "integer"
          },
          "normal": {
            "description": "the drawing plane's normal",
            "items": {
              "type": "number"
            },
            "type": "array"
          },
          "path": {
            "description": "chord only: the run's vertex positions, first to last",
            "items": {
              "type": "array"
            },
            "type": "array"
          },
          "region": {
            "description": "sub_face only: the region's unit key (rgn_…) on that plane, as hew.sketch.units reports it",
            "type": "string"
          },
          "unit": {
            "description": "the island's unit key (isl_…) on that plane, as hew.sketch.units reports it",
            "type": "string"
          }
        },
        "required": [
          "kind",
          "at"
        ],
        "type": "object"
      },
      "type": "array"
    }
  },
  "required": [
    "imprints",
    "curve_units"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_entity`

### `hew.solid.intersect`

- **Version:** 1
- **Tier:** Required
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Boolean intersection of two or more solids: the material in all of them.

**Params schema:**

```json
{
  "properties": {
    "a": {
      "description": "a world node id (obj_/grp_/ins_), or {path: [instance, …, object]}: a definition member through one placement, edited in the definition so every placement follows",
      "oneOf": [
        {
          "type": "string"
        },
        {
          "additionalProperties": false,
          "properties": {
            "path": {
              "items": {
                "type": "string"
              },
              "minItems": 1,
              "type": "array"
            }
          },
          "required": [
            "path"
          ],
          "type": "object"
        }
      ]
    },
    "b": {
      "description": "a world node id; with a by path, a world object (subtract only, consumed) or {path} to a member of the same definition by the same path",
      "oneOf": [
        {
          "type": "string"
        },
        {
          "additionalProperties": false,
          "properties": {
            "path": {
              "items": {
                "type": "string"
              },
              "minItems": 1,
              "type": "array"
            }
          },
          "required": [
            "path"
          ],
          "type": "object"
        }
      ]
    },
    "material": {
      "description": "painted on every node the result names, as hew.material.paint would (each Object of a group result), in the same undo step; null unpaints",
      "type": [
        "string",
        "null"
      ]
    },
    "name": {
      "description": "set on every node the result names, as hew.entity.rename would, in the same undo step",
      "type": "string"
    },
    "operands": {
      "description": "every node in order, two or more world node ids, instead of a and b: a union of all of them, the first minus the union of the rest, or the intersection of all, as one undo step. Two operands are the a and b call; a path operand, a transient cutter and unlink take a and b",
      "items": {
        "type": "string"
      },
      "minItems": 2,
      "type": "array"
    },
    "tags": {
      "description": "tag paths put on every node the result names, each as hew.tag.assign would, in the same undo step",
      "items": {
        "items": {
          "type": "string"
        },
        "minItems": 1,
        "type": "array"
      },
      "type": "array"
    },
    "unlink": {
      "description": "true: a placement operand (an instance, a member by path, or a group holding one) is unlinked and exploded into plain solids, then joined; its other copies keep the shared solid. Without it such an operand refuses would_unlink. Ignored when no operand is a placement, and in a call with three or more operands, where a placement refuses boolean_operand_has_instance",
      "type": "boolean"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "note": {
      "description": "present with pieces: why the result is several, in words for this operation",
      "type": "string"
    },
    "pieces": {
      "description": "present when the result is a group of pieces: how many",
      "type": "integer"
    },
    "result": {
      "description": "the result node: one object, or a group when the result is several pieces (a Union of operands that only touch, an Intersect of several overlaps)",
      "type": "string"
    },
    "tidied": {
      "description": "present only when the boolean's cut left faces narrower than feature_min (0.1 µm): it merged them into their neighbors, moving no point farther than twice feature_min, or kept them when merging could not give a valid solid. Several booleans in one command sum",
      "properties": {
        "faces_split": {
          "description": "faces split into flat triangles because a moved point bent them",
          "minimum": 0,
          "type": "integer"
        },
        "feature_min": {
          "description": "meters: 1e-7",
          "type": "number"
        },
        "max_move": {
          "description": "meters, at most twice feature_min",
          "minimum": 0,
          "type": "number"
        },
        "points_moved": {
          "minimum": 0,
          "type": "integer"
        },
        "sites": {
          "description": "one point per place something was merged, the first 16: world coordinates, except where the boolean ran in a definition's own geometry (a push_pull on a definition member, a rejoin of a definition's pieces), which reports the definition's coordinates",
          "items": {
            "items": {
              "type": "number"
            },
            "maxItems": 3,
            "minItems": 3,
            "type": "array"
          },
          "maxItems": 16,
          "type": "array"
        },
        "sites_total": {
          "minimum": 0,
          "type": "integer"
        },
        "slivers_kept": {
          "description": "faces under feature_min the result still holds",
          "minimum": 0,
          "type": "integer"
        },
        "slivers_merged": {
          "description": "faces under feature_min the merge removed",
          "minimum": 0,
          "type": "integer"
        }
      },
      "required": [
        "slivers_merged",
        "slivers_kept",
        "points_moved",
        "max_move",
        "faces_split",
        "sites",
        "sites_total",
        "feature_min"
      ],
      "type": "object"
    },
    "unlinked": {
      "description": "present when unlink: true split placements off: the placements exploded",
      "items": {
        "type": "string"
      },
      "type": "array"
    }
  },
  "required": [
    "result"
  ],
  "type": "object"
}
```

**Refusals:**

- `boolean_needs_two` — Select at least two objects to combine.
- `boolean_operand_has_instance` — Combining can't consume a component instance — its geometry is shared with every copy. Explode the instance (or Make Unique, then Explode) first.
- `boolean_operand_not_solid` — Something in that selection isn't solid, so it can't be combined. To make it solid, select it and choose Object ▸ Make Solid…
- `boolean_operand_empty` — That selection has no solids to combine. Pick a solid object or a group of solids.
- `grouped_operand` — This operation can't target an object inside a group. Ungroup it, or leave the group context, first.
- `degenerate_contact` — The objects only touch, or graze each other along an edge or at a corner, so there is no clean solid to make. Nudge one object a little and try again.
- `non_planar_input` — One of these objects has a face that isn't flat enough to combine.
- `degenerate_input` — One of these objects has a face with no area. Use Model Health ▸ Remove degenerate faces first.
- `operand_face_not_flat` — One of these objects has a face that isn't flat enough to cut. Some imported models have them. Try the cut on a different part of the object, or export the model again from the program it came from with its faces as triangles.
- `arrangement_failed` — Hew couldn't work out a clean result where these two objects meet. Move one of them a little and try again. If it keeps happening, please send a bug report with Help ▸ Report Bug.
- `result_too_thin` — The cut passes so close to a corner or edge that it would leave a piece too thin to keep. Move one of the objects a tiny bit (a hundredth of a millimeter is enough) and try again.
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_group` — That group is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_instance` — That component instance is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_entity`
- `unknown_occurrence`
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `explode_session_scope` — That isn't available while a group or component is open for editing. Exit it first, then try again.
- `face_not_flat` — That shape is too far from the origin, or would be stretched too far, for its faces to stay flat, so it was refused. Try moving it closer to the origin, or use a smaller change.
- `would_unlink`
- `unknown_material` — That material is no longer in the palette. Pick another swatch.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.solid.loft`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Skin a new solid through closed shapes in order, optionally to an apex and along rails, as the Loft tool does.

> **Preview.** Part of the preview feature Loft (`loft`). Only a preview build serves it; a production build leaves it out of every listing and refuses it with `preview_only`.

**Params schema:**

```json
{
  "properties": {
    "apex": {
      "description": "[x, y, z] or a derived-point locator: the point the loft ends in"
    },
    "consume": {
      "description": "use up the region profiles: their edges leave the sketch in the same undo step, and an emptied sketch goes away. An edge shared with a region that is not a profile stays, and so does an edge of a rail. Faces and outlines are not affected. Default false",
      "type": "boolean"
    },
    "material": {
      "description": "painted on every node the result names, as hew.material.paint would (each Object of a group result), in the same undo step; null unpaints",
      "type": [
        "string",
        "null"
      ]
    },
    "name": {
      "description": "set on every node the result names, as hew.entity.rename would, in the same undo step",
      "type": "string"
    },
    "profiles": {
      "description": "closed shapes without holes, in loft order",
      "items": {
        "oneOf": [
          {
            "description": "a sketch region id",
            "type": "string"
          },
          {
            "properties": {
              "face": {
                "description": "HEW_API.md §5.2 face locator of a world object's face",
                "type": "object"
              }
            },
            "required": [
              "face"
            ],
            "type": "object"
          },
          {
            "properties": {
              "outline": {
                "description": "{plane: {origin, normal}, loops: [[[x,y,z], ...]]} in world coordinates: exactly one loop, straight segments only, no sketch needed",
                "type": "object"
              }
            },
            "required": [
              "outline"
            ],
            "type": "object"
          }
        ]
      },
      "type": "array"
    },
    "rails": {
      "description": "up to two paths touching every profile at a vertex or a start marker",
      "items": {
        "description": "{\"curve\": <sketch curve id>} or {\"face\": <face locator>} (its boundary loop)"
      },
      "maxItems": 2,
      "type": "array"
    },
    "start_offsets": {
      "description": "per profile: move its correspondence start by this many start candidates: corners where every profile has the same number of corners, else vertices",
      "items": {
        "type": "integer"
      },
      "type": "array"
    },
    "stations": {
      "description": "stations between consecutive profiles (1 = ruled); default 1 for two shapes without rails, else 8",
      "minimum": 1,
      "type": "integer"
    },
    "tags": {
      "description": "tag paths put on every node the result names, each as hew.tag.assign would, in the same undo step",
      "items": {
        "items": {
          "type": "string"
        },
        "minItems": 1,
        "type": "array"
      },
      "type": "array"
    }
  },
  "required": [
    "profiles"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "kept": {
      "description": "only with `consume`: indexes into `profiles` of the regions left in place because their sketch is locked; empty when none was",
      "items": {
        "type": "integer"
      },
      "type": "array"
    },
    "object_id": {
      "type": "string"
    }
  },
  "required": [
    "object_id"
  ],
  "type": "object"
}
```

**Refusals:**

- `open_profile` — Loft needs closed shapes. Close this one first.
- `loft_profile_has_hole` — Loft needs shapes without holes. Shell the lofted solid to hollow it.
- `loft_needs_two_profiles` — Loft needs at least two shapes, or one shape and a point.
- `loft_too_many_rails` — Loft takes at most two rails.
- `rail_misses_profile` — Each rail must run through a matching corner or point on every shape you loft between, and two rails must line the shapes up the same way.
- `self_intersecting` — The result would pass through itself.
- `amount_out_of_range` — That amount is out of range.
- `shape_degenerate` — That change didn't produce a valid solid. The model is unchanged.
- `unknown_region` — That profile is no longer there. The model changed since its id was read. Query the sketch's regions again and use a current id.
- `unknown_sketch` — That sketch is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_face` — That face is no longer there. The model changed since it was read. Query the object's faces again and pick a current one.
- `unknown_entity`
- `locator_missed`
- `ambiguous_locator`
- `follow_me_in_component_unsupported`
- `unimplemented`
- `unknown_material` — That material is no longer in the palette. Pick another swatch.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.solid.mark_surface`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Mark an open object as a surface on purpose (or clear the mark); hew.doc.health keeps listing it, flagged accepted.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "accepted": {
      "default": true,
      "description": "false clears the mark",
      "type": "boolean"
    },
    "id": {
      "description": "The same as `object`; give one of the two, not both.",
      "type": "string"
    },
    "object": {
      "type": "string"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "accepted": {
      "type": "boolean"
    },
    "object_id": {
      "type": "string"
    }
  },
  "required": [
    "object_id",
    "accepted"
  ],
  "type": "object"
}
```

**Refusals:**

- `object_is_solid` — This is already solid, so there's nothing to close. Use Push/Pull to change its shape.
- `unknown_entity`
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.solid.mend`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Mend an open object: merge nearby points, remove zero-width folds, separate pinched parts and fill small gaps, as one undo step.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "fill": {
      "description": "\"holes\" (default) fills every gap that is a hole; an array of hew.doc.health rim indices fills those; false or null fills none",
      "oneOf": [
        {
          "enum": [
            "holes"
          ],
          "type": "string"
        },
        {
          "items": {
            "minimum": 0,
            "type": "integer"
          },
          "type": "array"
        },
        {
          "enum": [
            false
          ],
          "type": "boolean"
        },
        {
          "type": "null"
        }
      ]
    },
    "folds": {
      "description": "remove zero-width folds at open edges (default true)",
      "type": "boolean"
    },
    "id": {
      "description": "The same as `object`; give one of the two, not both.",
      "type": "string"
    },
    "object": {
      "description": "obj_ id (a world object or a component member)",
      "type": "string"
    },
    "require_solid": {
      "description": "refuse still_open instead of committing a result that is not watertight (default false)",
      "type": "boolean"
    },
    "split": {
      "description": "separate pinched parts; islands become objects of their own (default true)",
      "type": "boolean"
    },
    "weld": {
      "description": "merge points closer than this many meters; omitted or true = the object's default distance, false or null = no merge",
      "type": [
        "number",
        "boolean",
        "null"
      ]
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "closed": {
      "description": "the object is now a solid",
      "type": "boolean"
    },
    "collapsed_faces": {
      "description": "faces the merge collapsed, dropped",
      "type": "integer"
    },
    "fill_triangles": {
      "type": "integer"
    },
    "filled_rims": {
      "type": "integer"
    },
    "folds_removed": {
      "description": "zero-width folds removed",
      "type": "integer"
    },
    "object_id": {
      "type": "string"
    },
    "pieces": {
      "description": "obj_ ids of the parts cut loose",
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "pieces_closed": {
      "type": "integer"
    },
    "reversed": {
      "type": "boolean"
    },
    "seam_folds": {
      "description": "zero-width doublings-back cut out of faces while stitching seams",
      "type": "integer"
    },
    "skipped_rims": {
      "items": {
        "properties": {
          "object": {
            "description": "0 the mended object, i+1 piece i",
            "type": "integer"
          },
          "reason": {
            "description": "why the rim was left open: a refusal code such as fill_crosses_faces",
            "type": "string"
          },
          "rim": {
            "description": "that object's hew.doc.health rim index after the Mend; null when no open rim passes there",
            "type": [
              "integer",
              "null"
            ]
          }
        },
        "type": "object"
      },
      "type": "array"
    },
    "soft_seams": {
      "description": "edges the Mend left between faces on one plane, made soft so it adds no drawing",
      "type": "integer"
    },
    "split_edges": {
      "type": "integer"
    },
    "split_vertices": {
      "type": "integer"
    },
    "stitched_rims": {
      "description": "of filled_rims, seams closed by stitching",
      "type": "integer"
    },
    "weld_max_move": {
      "description": "farthest a merged point moved (m)",
      "type": "number"
    },
    "welded_vertices": {
      "description": "points merged away",
      "type": "integer"
    }
  },
  "required": [
    "object_id",
    "welded_vertices",
    "pieces",
    "filled_rims",
    "skipped_rims",
    "closed"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_entity`
- `explode_session_scope` — That isn't available while a group or component is open for editing. Exit it first, then try again.
- `invalid` — Hew couldn't make this change without damaging the object, so nothing changed. Please send the file with Help ▸ Report Bug.
- `unknown_rim` — That opening is already closed. Check the list again for what is left.
- `nothing_to_mend` — Nothing to mend here: no nearby points, touching parts or small gaps.
- `weld_distance_out_of_range` — That distance for merging points is out of range. Try a distance nearer the one first shown.
- `weld_folds_faces` — Merging those points would fold faces onto each other. Turn on Separate parts that touch at a point too.
- `weld_collapses_object` — Merging points that far apart would leave nothing. Try a smaller distance.
- `fill_crosses_faces` — Filling this gap would cut through other faces, so it was left open.
- `fill_rim_too_small` — This gap is too small or thin to fill.
- `cap_would_be_coplanar` — This is a flat panel, not an open shape. Keep it as a panel, or add thickness to make it solid.
- `still_open` — Mend would leave this object open, so nothing was changed.
- `fold_removal_pinches` — Removing those overlaps would leave parts touching at one point. Turn on Separate parts that touch at a point too.
- `weld_flips_faces` — Merging points that far apart would turn a thin face over onto its neighbor. Try a smaller distance.
- `mend_opens_object` — Mend would leave this object more open than it is now, so nothing was changed. Try a smaller distance.
- `weld_flattens_object` — Merging points that far apart would press the sides of a thin part together. Try a smaller distance.
- `non_manifold_rim` — The edges around this opening branch off in more than one direction, so Hew can't tell where a face goes. Fix those edges by hand first.
- `rim_not_planar` — This opening isn't flat, so one face can't close it. Mend in Model Health can fill small ones; otherwise draw faces across it by hand.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.solid.move_imprint`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Kept for compatibility: slide a drawn shape (sub-face or chord island) in its plane; hew.sketch.move is the general form.

**Params schema:**

```json
{
  "properties": {
    "imprint": {
      "description": "HEW_API.md §5.2 face locator ({object,at} | {object,ray} | {\"$face\":\"label#key\"}) naming a sub-face; {object,at} also picks a CHORD when the point lies on one of its lines (a chord is tried first, then the sub-face containing the point)",
      "type": "object"
    },
    "offset": {
      "items": {
        "type": "number"
      },
      "maxItems": 3,
      "minItems": 3,
      "type": "array"
    }
  },
  "required": [
    "imprint",
    "offset"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "object_id": {
      "type": "string"
    }
  },
  "required": [
    "object_id"
  ],
  "type": "object"
}
```

**Refusals:**

- `not_in_plane` — A shape on a face can only move within the face's plane. Slide, turn, or scale it on the face, or delete it and draw it again where you want it.
- `not_an_imprint`
- `draft_boundary_edge_touched` — A solid's own edges can't be moved or erased by drawing. Push/Pull or a boolean changes the solid itself.
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_entity`
- `locator_missed`
- `ambiguous_locator`
- `face_token_unknown`
- `face_token_stale`
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.solid.project`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Drape a sketch's shape onto an object's faces, then engrave or emboss it.

> **Preview.** Part of the preview feature Project (`project`). Only a preview build serves it; a production build leaves it out of every listing and refuses it with `preview_only`.

**Params schema:**

```json
{
  "properties": {
    "depth": {
      "description": "meters; > 0 engraves, < 0 embosses; absent imprints only",
      "type": "number"
    },
    "id": {
      "description": "The same as `object`; give one of the two, not both.",
      "type": "string"
    },
    "mode": {
      "description": "straight (default) cuts along the projection and can go through a wall; follow offsets along the surface",
      "enum": [
        "straight",
        "follow"
      ]
    },
    "object": {
      "description": "the target object id",
      "type": "string"
    },
    "regions": {
      "description": "region ids of that sketch; default every region",
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "sketch": {
      "description": "the sketch whose shape is projected along its normal, toward the object",
      "type": "string"
    }
  },
  "required": [
    "sketch"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "faces": {
      "description": "how many faces the imprinted region has",
      "type": "integer"
    },
    "object_id": {
      "type": "string"
    }
  },
  "required": [
    "object_id",
    "faces"
  ],
  "type": "object"
}
```

**Refusals:**

- `project_misses` — The shape doesn't land on this object. Aim it at a face.
- `project_needs_closed_shape` — Project needs a closed shape. Close the drawing first.
- `would_sever` — That depth would cut the object apart. Use Push/Pull or Subtract to split it.
- `self_intersecting` — The result would pass through itself.
- `unsupported_shell_corner` — Can't thicken this corner: its faces don't meet in one point.
- `wall_too_thick` — The wall is too thick for this shape. Try a thinner wall.
- `shape_needs_solid` — This needs a solid. This object has gaps.
- `amount_out_of_range` — That amount is out of range.
- `shape_degenerate` — That change didn't produce a valid solid. The model is unchanged.
- `degenerate_contact` — The objects only touch, or graze each other along an edge or at a corner, so there is no clean solid to make. Nudge one object a little and try again.
- `non_planar_input` — One of these objects has a face that isn't flat enough to combine.
- `degenerate_input` — One of these objects has a face with no area. Use Model Health ▸ Remove degenerate faces first.
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_sketch` — That sketch is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_entity`
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.solid.push_pull`

- **Version:** 1
- **Tier:** Required
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Push/pull a face of a solid with the tool's full semantics; a face of a fillet or chamfer resizes or removes that blend, and a face next to one carries the blend along.

**Params schema:**

```json
{
  "properties": {
    "distance": {
      "description": "meters in the object's own units (the definition's for a member reached through a path, with no instance scale applied); positive moves the face outward. On a face of a fillet or chamfer along an outside edge, outward shrinks the blend and inward grows it; along an inside corner it is the other way round",
      "type": "number"
    },
    "face": {
      "description": "HEW_API.md §5.2 face locator: {object | path, at} | {object | path, ray} | {\"$face\":\"label#key\"}; path (or object as {path: [...]}) is an occurrence path [instance, …, object] that reaches a definition member through a placement, every placement following (at and ray stay in the leaf's frame, the definition's coordinates, not world coordinates)",
      "type": "object"
    },
    "material": {
      "description": "painted on every node the result names, as hew.material.paint would (each Object of a group result), in the same undo step; null unpaints",
      "type": [
        "string",
        "null"
      ]
    },
    "name": {
      "description": "set on every node the result names, as hew.entity.rename would, in the same undo step",
      "type": "string"
    },
    "tags": {
      "description": "tag paths put on every node the result names, each as hew.tag.assign would, in the same undo step",
      "items": {
        "items": {
          "type": "string"
        },
        "minItems": 1,
        "type": "array"
      },
      "type": "array"
    }
  },
  "required": [
    "face",
    "distance"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "description": "exactly one of object_id / object_ids is present, depending on the tool's three-way branch (HEW_API.md §7 semantics notes); a through push or pull is a boolean, so it can carry tidied",
  "properties": {
    "converted_blends": {
      "description": "ids of blends the push left as plain geometry (empty when none)",
      "items": {
        "type": "integer"
      },
      "type": "array"
    },
    "object_id": {
      "description": "the pushed/pulled object, still standing (in-place or sub-face case)",
      "type": "string"
    },
    "object_ids": {
      "description": "a through-cut's resulting pieces, replacing the source object",
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "removed_blends": {
      "description": "ids of blends the push removed (empty when none)",
      "items": {
        "type": "integer"
      },
      "type": "array"
    },
    "tidied": {
      "description": "present only when the boolean's cut left faces narrower than feature_min (0.1 µm): it merged them into their neighbors, moving no point farther than twice feature_min, or kept them when merging could not give a valid solid. Several booleans in one command sum",
      "properties": {
        "faces_split": {
          "description": "faces split into flat triangles because a moved point bent them",
          "minimum": 0,
          "type": "integer"
        },
        "feature_min": {
          "description": "meters: 1e-7",
          "type": "number"
        },
        "max_move": {
          "description": "meters, at most twice feature_min",
          "minimum": 0,
          "type": "number"
        },
        "points_moved": {
          "minimum": 0,
          "type": "integer"
        },
        "sites": {
          "description": "one point per place something was merged, the first 16: world coordinates, except where the boolean ran in a definition's own geometry (a push_pull on a definition member, a rejoin of a definition's pieces), which reports the definition's coordinates",
          "items": {
            "items": {
              "type": "number"
            },
            "maxItems": 3,
            "minItems": 3,
            "type": "array"
          },
          "maxItems": 16,
          "type": "array"
        },
        "sites_total": {
          "minimum": 0,
          "type": "integer"
        },
        "slivers_kept": {
          "description": "faces under feature_min the result still holds",
          "minimum": 0,
          "type": "integer"
        },
        "slivers_merged": {
          "description": "faces under feature_min the merge removed",
          "minimum": 0,
          "type": "integer"
        }
      },
      "required": [
        "slivers_merged",
        "slivers_kept",
        "points_moved",
        "max_move",
        "faces_split",
        "sites",
        "sites_total",
        "feature_min"
      ],
      "type": "object"
    }
  },
  "type": "object"
}
```

**Refusals:**

- `object_not_solid` — This object isn't solid, so it can't be pushed or pulled. To make it solid, select it and choose Object ▸ Make Solid…
- `distance_too_small` — That distance is too small to build anything. Send a larger distance.
- `would_vanish` — Pushing that far would remove the whole object. Push a shorter distance, or delete the object instead.
- `non_manifold_result` — The walls this would create run into the object's other geometry. Try a different distance, or reshape the surrounding faces first.
- `not_a_sub_face` — Push/Pull here needs a shape drawn on the face. Draw a closed outline on the face first.
- `radius_vanishes` — Pushing that far would shrink the curved wall to nothing. Push a shorter distance.
- `wall_neighbor_non_planar` — Moving this face would bend a face that touches it out of flat, so it was refused. Adjust or simplify the touching faces first.
- `blend_modified` — This fillet has been changed and can't be edited. It's ordinary geometry now.
- `dependent_blend` — A fillet that runs into this one can't be rebuilt after that change. Change or remove that fillet first.
- `radius_too_large` — That radius doesn't fit here. Try a smaller one.
- `profile_too_wide` — This profile is wider than the face it has to fit on. Try a smaller profile or a smaller size.
- `unsupported_edge` — This edge can't be filleted yet.
- `unsupported_vertex` — Can't blend this corner. Try these edges one at a time.
- `blend_faces_flush` — The two surfaces meet smoothly here, with no edge between them, as two pipes of the same size do. There's nothing to round, chamfer, or cove there. Make one part a little larger or smaller.
- `obstructed` — The fillet would cut into other geometry.
- `blend_degenerate` — That fillet didn't produce a valid solid. The model is unchanged.
- `unknown_face` — That face is no longer there. The model changed since it was read. Query the object's faces again and pick a current one.
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `grouped_operand` — This operation can't target an object inside a group. Ungroup it, or leave the group context, first.
- `unknown_entity`
- `locator_missed`
- `ambiguous_locator`
- `face_token_unknown`
- `face_token_stale`
- `unknown_occurrence`
- `explode_session_scope` — That isn't available while a group or component is open for editing. Exit it first, then try again.
- `not_an_object`
- `unknown_material` — That material is no longer in the palette. Pick another swatch.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.solid.rejoin`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Rejoin one seam family of split pieces as a single solid (Model Health's Rejoin as one solid); one undo entry.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "as": {
      "enum": [
        "one_solid"
      ],
      "type": "string"
    },
    "family": {
      "description": "index into the families of hew.doc.health over the whole model (the family a hew.query.occurrences row reports), resolved when the call runs; an index read from a hew.doc.health call with an objects scope may name a different family",
      "minimum": 0,
      "type": "integer"
    }
  },
  "required": [
    "family",
    "as"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "object": {
      "description": "obj_ id of the joined solid; it keeps the largest piece's name, tags, and attributes",
      "type": "string"
    },
    "tidied": {
      "description": "present only when the boolean's cut left faces narrower than feature_min (0.1 µm): it merged them into their neighbors, moving no point farther than twice feature_min, or kept them when merging could not give a valid solid. Several booleans in one command sum",
      "properties": {
        "faces_split": {
          "description": "faces split into flat triangles because a moved point bent them",
          "minimum": 0,
          "type": "integer"
        },
        "feature_min": {
          "description": "meters: 1e-7",
          "type": "number"
        },
        "max_move": {
          "description": "meters, at most twice feature_min",
          "minimum": 0,
          "type": "number"
        },
        "points_moved": {
          "minimum": 0,
          "type": "integer"
        },
        "sites": {
          "description": "one point per place something was merged, the first 16: world coordinates, except where the boolean ran in a definition's own geometry (a push_pull on a definition member, a rejoin of a definition's pieces), which reports the definition's coordinates",
          "items": {
            "items": {
              "type": "number"
            },
            "maxItems": 3,
            "minItems": 3,
            "type": "array"
          },
          "maxItems": 16,
          "type": "array"
        },
        "sites_total": {
          "minimum": 0,
          "type": "integer"
        },
        "slivers_kept": {
          "description": "faces under feature_min the result still holds",
          "minimum": 0,
          "type": "integer"
        },
        "slivers_merged": {
          "description": "faces under feature_min the merge removed",
          "minimum": 0,
          "type": "integer"
        }
      },
      "required": [
        "slivers_merged",
        "slivers_kept",
        "points_moved",
        "max_move",
        "faces_split",
        "sites",
        "sites_total",
        "feature_min"
      ],
      "type": "object"
    }
  },
  "required": [
    "object"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_family`
- `not_cappable`
- `rejoin_not_possible` — These pieces can't be joined into one solid. An opening may keep the result open, there may be only one piece, the pieces may sit in different groups, they may not fit together into one solid, or they may be in a group inside a component, which Hew can't rejoin yet. Use Rejoin to close each piece instead.
- `rim_not_planar` — This opening isn't flat, so one face can't close it. Mend in Model Health can fill small ones; otherwise draw faces across it by hand.
- `rim_self_intersecting` — The edge of this opening crosses itself, so one face can't close it. Draw faces across it by hand.
- `cap_would_be_coplanar` — This is a flat panel, not an open shape. Keep it as a panel, or add thickness to make it solid.
- `non_manifold_rim` — The edges around this opening branch off in more than one direction, so Hew can't tell where a face goes. Fix those edges by hand first.
- `caps_overlap` — A face here would overlap another part of this object. Close all of the object's openings together, or draw faces across this one by hand.
- `invalid` — Hew couldn't make this change without damaging the object, so nothing changed. Please send the file with Help ▸ Report Bug.
- `degenerate_contact` — The objects only touch, or graze each other along an edge or at a corner, so there is no clean solid to make. Nudge one object a little and try again.
- `operand_face_not_flat` — One of these objects has a face that isn't flat enough to cut. Some imported models have them. Try the cut on a different part of the object, or export the model again from the program it came from with its faces as triangles.
- `arrangement_failed` — Hew couldn't work out a clean result where these two objects meet. Move one of them a little and try again. If it keeps happening, please send a bug report with Help ▸ Report Bug.
- `result_too_thin` — The cut passes so close to a corner or edge that it would leave a piece too thin to keep. Move one of the objects a tiny bit (a hundredth of a millimeter is enough) and try again.
- `boolean_operand_not_solid` — Something in that selection isn't solid, so it can't be combined. To make it solid, select it and choose Object ▸ Make Solid…
- `boolean_operand_empty` — That selection has no solids to combine. Pick a solid object or a group of solids.
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `explode_session_scope` — That isn't available while a group or component is open for editing. Exit it first, then try again.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.solid.remove_blend`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Remove a fillet or chamfer, restoring the sharp edges, by naming any face of it.

**Params schema:**

```json
{
  "properties": {
    "face": {
      "description": "HEW_API.md §5.2 face locator of any face of the blend",
      "type": "object"
    }
  },
  "required": [
    "face"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "converted_blends": {
      "description": "ids of blends the removal left as plain geometry",
      "items": {
        "type": "integer"
      },
      "type": "array"
    },
    "extended_blends": {
      "description": "ids of blends the removal grew past an exact pick onto an edge they did not have before",
      "items": {
        "type": "integer"
      },
      "type": "array"
    },
    "object_id": {
      "type": "string"
    },
    "removed_blends": {
      "description": "ids of other blends the removal took with it",
      "items": {
        "type": "integer"
      },
      "type": "array"
    }
  },
  "required": [
    "object_id"
  ],
  "type": "object"
}
```

**Refusals:**

- `blend_modified` — This fillet has been changed and can't be edited. It's ordinary geometry now.
- `dependent_blend` — A fillet that runs into this one can't be rebuilt after that change. Change or remove that fillet first.
- `unknown_blend` — That face isn't part of a fillet.
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_face` — That face is no longer there. The model changed since it was read. Query the object's faces again and pick a current one.
- `unknown_entity`
- `locator_missed`
- `ambiguous_locator`
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.solid.remove_degenerate_faces`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Remove an object's zero-width and sub-tolerance faces, keeping it closed.

> **Preview.** Part of the preview feature Remove degenerate faces (`remove-degenerate-faces`). Only a preview build serves it; a production build leaves it out of every listing and refuses it with `preview_only`.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "id": {
      "description": "The same as `object`; give one of the two, not both.",
      "type": "string"
    },
    "object": {
      "description": "obj_ id (a world object or a component member)",
      "type": "string"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "removed": {
      "description": "faces removed",
      "type": "integer"
    }
  },
  "required": [
    "removed"
  ],
  "type": "object"
}
```

**Refusals:**

- `object_is_solid` — This is already solid, so there's nothing to close. Use Push/Pull to change its shape.
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_entity`
- `explode_session_scope` — That isn't available while a group or component is open for editing. Exit it first, then try again.
- `invalid` — Hew couldn't make this change without damaging the object, so nothing changed. Please send the file with Help ▸ Report Bug.
- `nothing_to_remove` — No degenerate faces found.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.solid.resize_blend`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Resize a fillet or chamfer (or switch it between round and chamfer) by naming any face of it.

**Params schema:**

```json
{
  "properties": {
    "distance": {
      "description": "a chamfer's size, the same on both faces; not with distances, radius, profile, width or segments",
      "exclusiveMinimum": 0,
      "type": "number"
    },
    "distances": {
      "description": "a chamfer's two sizes; not with distance, radius, profile, width or segments",
      "items": {
        "type": "number"
      },
      "maxItems": 2,
      "minItems": 2,
      "type": "array"
    },
    "face": {
      "description": "HEW_API.md §5.2 face locator of any face of the blend",
      "type": "object"
    },
    "profile": {
      "description": "the shape to resize to: \"round\" (default), \"cove\", \"bullnose\", a built-in id such as \"builtin:ogee\", or a Library profile's id; not with distance or distances",
      "type": "string"
    },
    "radius": {
      "description": "a fillet's size; not with distance or distances",
      "exclusiveMinimum": 0,
      "type": "number"
    },
    "segments": {
      "description": "facets across the arc: 2 to 96 for a round, cove or bullnose, 1 to 96 for a profile; not with distance or distances",
      "maximum": 96,
      "minimum": 1,
      "type": "integer"
    },
    "width": {
      "description": "a profile's width; not with distance or distances",
      "exclusiveMinimum": 0,
      "type": "number"
    }
  },
  "required": [
    "face"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "description": "an edge blend answers object_id, blend_ids, faces and size (meters; null for a bullnose); a 2D corner answers sketch_id or object_id",
  "properties": {
    "blend_ids": {
      "items": {
        "type": "integer"
      },
      "type": "array"
    },
    "converted_blends": {
      "description": "ids of blends the command left as plain geometry, a resized blend that its own resize left plain included",
      "items": {
        "type": "integer"
      },
      "type": "array"
    },
    "extended_blends": {
      "description": "ids of blends the command grew past an exact pick onto an edge they did not have before (empty when none)",
      "items": {
        "type": "integer"
      },
      "type": "array"
    },
    "faces": {
      "description": "new blend faces",
      "type": "integer"
    },
    "object_id": {
      "type": "string"
    },
    "removed_blends": {
      "description": "ids of other blends the command removed",
      "items": {
        "type": "integer"
      },
      "type": "array"
    },
    "sketch_id": {
      "description": "a corner of a world sketch: the sketch",
      "type": "string"
    }
  },
  "type": "object"
}
```

**Refusals:**

- `blend_modified` — This fillet has been changed and can't be edited. It's ordinary geometry now.
- `dependent_blend` — A fillet that runs into this one can't be rebuilt after that change. Change or remove that fillet first.
- `unknown_blend` — That face isn't part of a fillet.
- `radius_too_large` — That radius doesn't fit here. Try a smaller one.
- `blend_degenerate` — That fillet didn't produce a valid solid. The model is unchanged.
- `profile_too_wide` — This profile is wider than the face it has to fit on. Try a smaller profile or a smaller size.
- `segments_out_of_range` — Use between 2 and 96 segments.
- `unsupported_edge` — This edge can't be filleted yet.
- `unsupported_vertex` — Can't blend this corner. Try these edges one at a time.
- `blend_faces_flush` — The two surfaces meet smoothly here, with no edge between them, as two pipes of the same size do. There's nothing to round, chamfer, or cove there. Make one part a little larger or smaller.
- `obstructed` — The fillet would cut into other geometry.
- `invalid_profile` — This profile shape isn't valid. Redraw it as one open chain.
- `unknown_profile` — That profile isn't built in. Pick one from the profile list.
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_face` — That face is no longer there. The model changed since it was read. Query the object's faces again and pick a current one.
- `unknown_entity`
- `locator_missed`
- `ambiguous_locator`
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.solid.revolve`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Turn a profile about an axis in its plane into a solid, as the Revolve tool does.

> **Preview.** Part of the preview feature Revolve (`revolve`). Only a preview build serves it; a production build leaves it out of every listing and refuses it with `preview_only`.

**Params schema:**

```json
{
  "properties": {
    "angle": {
      "description": "radians, 0 < |angle| ≤ 2π, right-hand rule about from→to; default 2π (a closed solid)",
      "type": "number"
    },
    "axis": {
      "description": "a line lying in the profile's plane",
      "oneOf": [
        {
          "properties": {
            "from": {
              "description": "[x, y, z] or a derived-point locator (HEW_API.md §5.3)"
            },
            "to": {
              "description": "[x, y, z] or a derived-point locator (HEW_API.md §5.3)"
            }
          },
          "required": [
            "from",
            "to"
          ],
          "type": "object"
        },
        {
          "properties": {
            "edge": {
              "description": "a solid or sketch edge locator; the axis is its line"
            }
          },
          "required": [
            "edge"
          ],
          "type": "object"
        }
      ]
    },
    "material": {
      "description": "painted on every node the result names, as hew.material.paint would (each Object of a group result), in the same undo step; null unpaints",
      "type": [
        "string",
        "null"
      ]
    },
    "name": {
      "description": "set on every node the result names, as hew.entity.rename would, in the same undo step",
      "type": "string"
    },
    "profile": {
      "oneOf": [
        {
          "description": "a sketch region id",
          "type": "string"
        },
        {
          "properties": {
            "face": {
              "description": "HEW_API.md §5.2 face locator of a world object's face",
              "type": "object"
            }
          },
          "required": [
            "face"
          ],
          "type": "object"
        }
      ]
    },
    "segments": {
      "description": "facets per full turn; default the drawing tools' count at the profile's largest distance from the axis",
      "maximum": 1024,
      "minimum": 3,
      "type": "integer"
    },
    "tags": {
      "description": "tag paths put on every node the result names, each as hew.tag.assign would, in the same undo step",
      "items": {
        "items": {
          "type": "string"
        },
        "minItems": 1,
        "type": "array"
      },
      "type": "array"
    }
  },
  "required": [
    "profile",
    "axis"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "object_id": {
      "type": "string"
    }
  },
  "required": [
    "object_id"
  ],
  "type": "object"
}
```

**Refusals:**

- `axis_not_in_profile_plane` — The axis has to lie in the plane of the shape. Move the axis onto that plane.
- `amount_out_of_range` — That amount is out of range.
- `profile_crosses_axis` — This profile crosses the circle's center axis, so revolving it would lose the geometry on one side. Draw the profile entirely on one side of the axis instead.
- `partial_sweep_on_pole` — A partial sweep can't cut open this shape — its profile touches the turning axis, so the pole only exists in the full revolution. Sweep the whole path, or move the profile off the axis.
- `sweep_self_intersects` — Following this path would make the shape run into itself. Shorten the path or use a smaller profile.
- `sweep_degenerate` — This profile can't be swept along that path into a valid solid. Simplify the profile or the path and try again.
- `follow_me_in_component_unsupported`
- `unknown_region` — That profile is no longer there. The model changed since its id was read. Query the sketch's regions again and use a current id.
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_face` — That face is no longer there. The model changed since it was read. Query the object's faces again and pick a current one.
- `unknown_entity`
- `locator_missed`
- `ambiguous_locator`
- `unknown_material` — That material is no longer in the palette. Pick another swatch.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.solid.rotate_imprint`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Kept for compatibility: turn a drawn shape about its plane's normal through a pivot; hew.sketch.rotate is the general form.

**Params schema:**

```json
{
  "properties": {
    "about": {
      "oneOf": [
        {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        },
        {
          "description": "a derived-point locator (HEW_API.md §5.3)",
          "type": "object"
        }
      ]
    },
    "angle": {
      "description": "radians",
      "type": "number"
    },
    "imprint": {
      "description": "HEW_API.md §5.2 face locator ({object,at} | {object,ray} | {\"$face\":\"label#key\"}) naming a sub-face; {object,at} also picks a CHORD when the point lies on one of its lines (a chord is tried first, then the sub-face containing the point)",
      "type": "object"
    }
  },
  "required": [
    "imprint",
    "angle",
    "about"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "object_id": {
      "type": "string"
    }
  },
  "required": [
    "object_id"
  ],
  "type": "object"
}
```

**Refusals:**

- `not_in_plane` — A shape on a face can only move within the face's plane. Slide, turn, or scale it on the face, or delete it and draw it again where you want it.
- `not_an_imprint`
- `draft_boundary_edge_touched` — A solid's own edges can't be moved or erased by drawing. Push/Pull or a boolean changes the solid itself.
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_entity`
- `locator_missed`
- `ambiguous_locator`
- `face_token_unknown`
- `face_token_stale`
- `no_such_point`
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.solid.scale_imprint`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Kept for compatibility: uniformly scale a drawn shape about an anchor in its plane (a negative factor turns it 180 degrees about the anchor and scales it by |factor|); hew.sketch.scale is the general form, and a mirror about a world axis of an axis-aligned drawing plane is hew.sketch.scale with a negative per-axis factor.

**Params schema:**

```json
{
  "properties": {
    "about": {
      "oneOf": [
        {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        },
        {
          "description": "a derived-point locator (HEW_API.md §5.3)",
          "type": "object"
        }
      ]
    },
    "factor": {
      "description": "uniform scale factor, finite and nonzero; a negative factor turns the shape 180 degrees about `about` and scales it by |factor| (a mirror about a world axis of an axis-aligned drawing plane is hew.sketch.scale with a negative per-axis factor)",
      "type": "number"
    },
    "imprint": {
      "description": "HEW_API.md §5.2 face locator ({object,at} | {object,ray} | {\"$face\":\"label#key\"}) naming a sub-face; {object,at} also picks a CHORD when the point lies on one of its lines (a chord is tried first, then the sub-face containing the point)",
      "type": "object"
    }
  },
  "required": [
    "imprint",
    "factor",
    "about"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "object_id": {
      "type": "string"
    }
  },
  "required": [
    "object_id"
  ],
  "type": "object"
}
```

**Refusals:**

- `not_in_plane` — A shape on a face can only move within the face's plane. Slide, turn, or scale it on the face, or delete it and draw it again where you want it.
- `not_an_imprint`
- `draft_boundary_edge_touched` — A solid's own edges can't be moved or erased by drawing. Push/Pull or a boolean changes the solid itself.
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_entity`
- `locator_missed`
- `ambiguous_locator`
- `face_token_unknown`
- `face_token_stale`
- `no_such_point`
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.solid.shell`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Hollow a solid to a wall of one thickness, leaving chosen faces open.

> **Preview.** Part of the preview feature Shell (`shell`). Only a preview build serves it; a production build leaves it out of every listing and refuses it with `preview_only`.

**Params schema:**

```json
{
  "properties": {
    "id": {
      "description": "The same as `object`; give one of the two, not both.",
      "type": "string"
    },
    "object": {
      "description": "an object id",
      "type": "string"
    },
    "open": {
      "items": {
        "description": "HEW_API.md §5.2 face locator of a face of `object` to leave open",
        "type": "object"
      },
      "type": "array"
    },
    "thickness": {
      "description": "wall thickness in meters; negative grows the wall outward",
      "type": "number"
    }
  },
  "required": [
    "thickness"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "object_id": {
      "type": "string"
    }
  },
  "required": [
    "object_id"
  ],
  "type": "object"
}
```

**Refusals:**

- `wall_too_thick` — The wall is too thick for this shape. Try a thinner wall.
- `self_intersecting` — The result would pass through itself.
- `unsupported_shell_corner` — Can't thicken this corner: its faces don't meet in one point.
- `shape_needs_solid` — This needs a solid. This object has gaps.
- `amount_out_of_range` — That amount is out of range.
- `shape_degenerate` — That change didn't produce a valid solid. The model is unchanged.
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_entity`
- `locator_missed`
- `ambiguous_locator`
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.solid.slice`

- **Version:** 1
- **Tier:** Required
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Slice a solid by a plane into two solids; the object may be a path to a definition member, sliced in the definition.

**Params schema:**

```json
{
  "properties": {
    "id": {
      "description": "The same as `object`; give one of the two, not both.",
      "oneOf": [
        {
          "type": "string"
        },
        {
          "additionalProperties": false,
          "properties": {
            "path": {
              "items": {
                "type": "string"
              },
              "minItems": 1,
              "type": "array"
            }
          },
          "required": [
            "path"
          ],
          "type": "object"
        }
      ]
    },
    "material": {
      "description": "painted on every node the result names, as hew.material.paint would (each Object of a group result), in the same undo step; null unpaints",
      "type": [
        "string",
        "null"
      ]
    },
    "name": {
      "description": "set on every node the result names, as hew.entity.rename would, in the same undo step",
      "type": "string"
    },
    "object": {
      "description": "a world object id, or {path: [instance, …, object]}: a definition member through one placement; the pieces stay in the definition and every placement follows",
      "oneOf": [
        {
          "type": "string"
        },
        {
          "additionalProperties": false,
          "properties": {
            "path": {
              "items": {
                "type": "string"
              },
              "minItems": 1,
              "type": "array"
            }
          },
          "required": [
            "path"
          ],
          "type": "object"
        }
      ]
    },
    "plane": {
      "description": "world coordinates, also through a path",
      "properties": {
        "normal": {
          "oneOf": [
            {
              "items": {
                "type": "number"
              },
              "maxItems": 3,
              "minItems": 3,
              "type": "array"
            },
            {
              "description": "a derived-point locator (HEW_API.md §5.3)",
              "type": "object"
            }
          ]
        },
        "origin": {
          "oneOf": [
            {
              "items": {
                "type": "number"
              },
              "maxItems": 3,
              "minItems": 3,
              "type": "array"
            },
            {
              "description": "a derived-point locator (HEW_API.md §5.3)",
              "type": "object"
            }
          ]
        }
      },
      "required": [
        "origin",
        "normal"
      ],
      "type": "object"
    },
    "tags": {
      "description": "tag paths put on every node the result names, each as hew.tag.assign would, in the same undo step",
      "items": {
        "items": {
          "type": "string"
        },
        "minItems": 1,
        "type": "array"
      },
      "type": "array"
    }
  },
  "required": [
    "plane"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "negative": {
      "type": "string"
    },
    "positive": {
      "type": "string"
    },
    "tidied": {
      "description": "present only when the boolean's cut left faces narrower than feature_min (0.1 µm): it merged them into their neighbors, moving no point farther than twice feature_min, or kept them when merging could not give a valid solid. Several booleans in one command sum",
      "properties": {
        "faces_split": {
          "description": "faces split into flat triangles because a moved point bent them",
          "minimum": 0,
          "type": "integer"
        },
        "feature_min": {
          "description": "meters: 1e-7",
          "type": "number"
        },
        "max_move": {
          "description": "meters, at most twice feature_min",
          "minimum": 0,
          "type": "number"
        },
        "points_moved": {
          "minimum": 0,
          "type": "integer"
        },
        "sites": {
          "description": "one point per place something was merged, the first 16: world coordinates, except where the boolean ran in a definition's own geometry (a push_pull on a definition member, a rejoin of a definition's pieces), which reports the definition's coordinates",
          "items": {
            "items": {
              "type": "number"
            },
            "maxItems": 3,
            "minItems": 3,
            "type": "array"
          },
          "maxItems": 16,
          "type": "array"
        },
        "sites_total": {
          "minimum": 0,
          "type": "integer"
        },
        "slivers_kept": {
          "description": "faces under feature_min the result still holds",
          "minimum": 0,
          "type": "integer"
        },
        "slivers_merged": {
          "description": "faces under feature_min the merge removed",
          "minimum": 0,
          "type": "integer"
        }
      },
      "required": [
        "slivers_merged",
        "slivers_kept",
        "points_moved",
        "max_move",
        "faces_split",
        "sites",
        "sites_total",
        "feature_min"
      ],
      "type": "object"
    }
  },
  "required": [
    "positive",
    "negative"
  ],
  "type": "object"
}
```

**Refusals:**

- `not_solid` — Only a solid can be sliced. To make it solid, select it and choose Object ▸ Make Solid…
- `plane_misses_solid` — The slicing plane doesn't pass through the object. Position the cut so it goes through the solid.
- `degenerate` — The cut lines up exactly with an existing face or edge, so it wouldn't create two pieces. Move the cut slightly.
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_entity`
- `unknown_occurrence`
- `unknown_instance` — That component instance is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `grouped_operand` — This operation can't target an object inside a group. Ungroup it, or leave the group context, first.
- `explode_session_scope` — That isn't available while a group or component is open for editing. Exit it first, then try again.
- `unknown_material` — That material is no longer in the palette. Pick another swatch.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.solid.soften`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Soften the edges of an object that bend less than an angle, so faceted walls read as smooth.

> **Preview.** Part of the preview feature Soften Edges (`soften`). Only a preview build serves it; a production build leaves it out of every listing and refuses it with `preview_only`.

**Params schema:**

```json
{
  "properties": {
    "id": {
      "description": "The same as `object`; give one of the two, not both.",
      "type": "string"
    },
    "max_angle": {
      "description": "radians: edges bending less than this are softened (coplanar and creased edges are left alone)",
      "exclusiveMaximum": 3.141592653589793,
      "exclusiveMinimum": 0,
      "type": "number"
    },
    "object": {
      "description": "an object id",
      "type": "string"
    }
  },
  "required": [
    "max_angle"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "softened": {
      "type": "integer"
    }
  },
  "required": [
    "softened"
  ],
  "type": "object"
}
```

**Refusals:**

- `amount_out_of_range` — That amount is out of range.
- `shape_degenerate` — That change didn't produce a valid solid. The model is unchanged.
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_entity`
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.solid.subtract`

- **Version:** 1
- **Tier:** Required
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Boolean subtraction: the first solid minus every other one; a may be a path to a definition member, cut through that placement so every placement shows the cut, by a world object or a transient prism or box.

**Params schema:**

```json
{
  "properties": {
    "a": {
      "description": "a world node id (obj_/grp_/ins_), or {path: [instance, …, object]}: a definition member through one placement, edited in the definition so every placement follows",
      "oneOf": [
        {
          "type": "string"
        },
        {
          "additionalProperties": false,
          "properties": {
            "path": {
              "items": {
                "type": "string"
              },
              "minItems": 1,
              "type": "array"
            }
          },
          "required": [
            "path"
          ],
          "type": "object"
        }
      ]
    },
    "b": {
      "description": "a world node id; with a by path, a world object (consumed), {path} to a member of the same definition by the same path, or a transient cutter {prism} | {box} in world coordinates (no object is created)",
      "oneOf": [
        {
          "type": "string"
        },
        {
          "additionalProperties": false,
          "properties": {
            "path": {
              "items": {
                "type": "string"
              },
              "minItems": 1,
              "type": "array"
            }
          },
          "required": [
            "path"
          ],
          "type": "object"
        },
        {
          "additionalProperties": false,
          "properties": {
            "prism": {
              "description": "{plane: {origin, normal}, loops: [[[x,y,z], ...], ...], distance}: the first loop outer, the rest holes",
              "type": "object"
            }
          },
          "required": [
            "prism"
          ],
          "type": "object"
        },
        {
          "additionalProperties": false,
          "properties": {
            "box": {
              "description": "{min, max, pose?}",
              "type": "object"
            }
          },
          "required": [
            "box"
          ],
          "type": "object"
        }
      ]
    },
    "material": {
      "description": "painted on every node the result names, as hew.material.paint would (each Object of a group result), in the same undo step; null unpaints",
      "type": [
        "string",
        "null"
      ]
    },
    "name": {
      "description": "set on every node the result names, as hew.entity.rename would, in the same undo step",
      "type": "string"
    },
    "operands": {
      "description": "every node in order, two or more world node ids, instead of a and b: a union of all of them, the first minus the union of the rest, or the intersection of all, as one undo step. Two operands are the a and b call; a path operand, a transient cutter and unlink take a and b",
      "items": {
        "type": "string"
      },
      "minItems": 2,
      "type": "array"
    },
    "tags": {
      "description": "tag paths put on every node the result names, each as hew.tag.assign would, in the same undo step",
      "items": {
        "items": {
          "type": "string"
        },
        "minItems": 1,
        "type": "array"
      },
      "type": "array"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "note": {
      "description": "present with pieces: why the result is several, in words for this operation",
      "type": "string"
    },
    "pieces": {
      "description": "present when the result is a group of pieces: how many",
      "type": "integer"
    },
    "result": {
      "description": "the result node: one object, or a group when the result is several pieces (a Union of operands that only touch, a Subtract that severs, an Intersect of several overlaps)",
      "type": "string"
    },
    "tidied": {
      "description": "present only when the boolean's cut left faces narrower than feature_min (0.1 µm): it merged them into their neighbors, moving no point farther than twice feature_min, or kept them when merging could not give a valid solid. Several booleans in one command sum",
      "properties": {
        "faces_split": {
          "description": "faces split into flat triangles because a moved point bent them",
          "minimum": 0,
          "type": "integer"
        },
        "feature_min": {
          "description": "meters: 1e-7",
          "type": "number"
        },
        "max_move": {
          "description": "meters, at most twice feature_min",
          "minimum": 0,
          "type": "number"
        },
        "points_moved": {
          "minimum": 0,
          "type": "integer"
        },
        "sites": {
          "description": "one point per place something was merged, the first 16: world coordinates, except where the boolean ran in a definition's own geometry (a push_pull on a definition member, a rejoin of a definition's pieces), which reports the definition's coordinates",
          "items": {
            "items": {
              "type": "number"
            },
            "maxItems": 3,
            "minItems": 3,
            "type": "array"
          },
          "maxItems": 16,
          "type": "array"
        },
        "sites_total": {
          "minimum": 0,
          "type": "integer"
        },
        "slivers_kept": {
          "description": "faces under feature_min the result still holds",
          "minimum": 0,
          "type": "integer"
        },
        "slivers_merged": {
          "description": "faces under feature_min the merge removed",
          "minimum": 0,
          "type": "integer"
        }
      },
      "required": [
        "slivers_merged",
        "slivers_kept",
        "points_moved",
        "max_move",
        "faces_split",
        "sites",
        "sites_total",
        "feature_min"
      ],
      "type": "object"
    }
  },
  "required": [
    "result"
  ],
  "type": "object"
}
```

**Refusals:**

- `boolean_needs_two` — Select at least two objects to combine.
- `boolean_operand_has_instance` — Combining can't consume a component instance — its geometry is shared with every copy. Explode the instance (or Make Unique, then Explode) first.
- `boolean_operand_not_solid` — Something in that selection isn't solid, so it can't be combined. To make it solid, select it and choose Object ▸ Make Solid…
- `boolean_operand_empty` — That selection has no solids to combine. Pick a solid object or a group of solids.
- `grouped_operand` — This operation can't target an object inside a group. Ungroup it, or leave the group context, first.
- `degenerate_contact` — The objects only touch, or graze each other along an edge or at a corner, so there is no clean solid to make. Nudge one object a little and try again.
- `non_planar_input` — One of these objects has a face that isn't flat enough to combine.
- `degenerate_input` — One of these objects has a face with no area. Use Model Health ▸ Remove degenerate faces first.
- `operand_face_not_flat` — One of these objects has a face that isn't flat enough to cut. Some imported models have them. Try the cut on a different part of the object, or export the model again from the program it came from with its faces as triangles.
- `arrangement_failed` — Hew couldn't work out a clean result where these two objects meet. Move one of them a little and try again. If it keeps happening, please send a bug report with Help ▸ Report Bug.
- `result_too_thin` — The cut passes so close to a corner or edge that it would leave a piece too thin to keep. Move one of the objects a tiny bit (a hundredth of a millimeter is enough) and try again.
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_group` — That group is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_instance` — That component instance is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_entity`
- `unknown_occurrence`
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `explode_session_scope` — That isn't available while a group or component is open for editing. Exit it first, then try again.
- `face_not_flat` — That shape is too far from the origin, or would be stretched too far, for its faces to stay flat, so it was refused. Try moving it closer to the origin, or use a smaller change.
- `nothing_removed` — Nothing was cut away: the solids only touch or sit apart. Check that each cutter is the shape you expect, then move it so it passes through the solid you're cutting.
- `mirrored_pose`
- `compute_too_large`
- `unknown_material` — That material is no longer in the palette. Pick another swatch.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.solid.thicken`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Pull a flat surface into a solid of the given thickness.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "centered": {
      "default": false,
      "description": "split the thickness evenly on both sides of the surface",
      "type": "boolean"
    },
    "distance": {
      "description": "meters along each face's front normal (negative: behind it)",
      "type": "number"
    },
    "id": {
      "description": "The same as `object`; give one of the two, not both.",
      "type": "string"
    },
    "object": {
      "type": "string"
    }
  },
  "required": [
    "distance"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "object_id": {
      "description": "the surface, now a solid",
      "type": "string"
    },
    "object_ids": {
      "description": "further separate pieces of the surface, each now a solid of its own",
      "items": {
        "type": "string"
      },
      "type": "array"
    }
  },
  "required": [
    "object_id",
    "object_ids"
  ],
  "type": "object"
}
```

**Refusals:**

- `object_is_solid` — This is already solid, so there's nothing to close. Use Push/Pull to change its shape.
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_entity`
- `explode_session_scope` — That isn't available while a group or component is open for editing. Exit it first, then try again.
- `invalid` — Hew couldn't make this change without damaging the object, so nothing changed. Please send the file with Help ▸ Report Bug.
- `not_a_flat_sheet` — Only flat panels can get a thickness this way. Close the openings of this shape instead.
- `thickness_too_small` — That thickness is too small. Enter at least 0.001 mm.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.solid.union`

- **Version:** 1
- **Tier:** Required
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Boolean union of two or more solids: the material in any of them.

**Params schema:**

```json
{
  "properties": {
    "a": {
      "description": "a world node id (obj_/grp_/ins_), or {path: [instance, …, object]}: a definition member through one placement, edited in the definition so every placement follows",
      "oneOf": [
        {
          "type": "string"
        },
        {
          "additionalProperties": false,
          "properties": {
            "path": {
              "items": {
                "type": "string"
              },
              "minItems": 1,
              "type": "array"
            }
          },
          "required": [
            "path"
          ],
          "type": "object"
        }
      ]
    },
    "b": {
      "description": "a world node id; with a by path, a world object (subtract only, consumed) or {path} to a member of the same definition by the same path",
      "oneOf": [
        {
          "type": "string"
        },
        {
          "additionalProperties": false,
          "properties": {
            "path": {
              "items": {
                "type": "string"
              },
              "minItems": 1,
              "type": "array"
            }
          },
          "required": [
            "path"
          ],
          "type": "object"
        }
      ]
    },
    "material": {
      "description": "painted on every node the result names, as hew.material.paint would (each Object of a group result), in the same undo step; null unpaints",
      "type": [
        "string",
        "null"
      ]
    },
    "name": {
      "description": "set on every node the result names, as hew.entity.rename would, in the same undo step",
      "type": "string"
    },
    "operands": {
      "description": "every node in order, two or more world node ids, instead of a and b: a union of all of them, the first minus the union of the rest, or the intersection of all, as one undo step. Two operands are the a and b call; a path operand, a transient cutter and unlink take a and b",
      "items": {
        "type": "string"
      },
      "minItems": 2,
      "type": "array"
    },
    "tags": {
      "description": "tag paths put on every node the result names, each as hew.tag.assign would, in the same undo step",
      "items": {
        "items": {
          "type": "string"
        },
        "minItems": 1,
        "type": "array"
      },
      "type": "array"
    },
    "unlink": {
      "description": "true: a placement operand (an instance, a member by path, or a group holding one) is unlinked and exploded into plain solids, then joined; its other copies keep the shared solid. Without it such an operand refuses would_unlink. Ignored when no operand is a placement, and in a call with three or more operands, where a placement refuses boolean_operand_has_instance",
      "type": "boolean"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "note": {
      "description": "present with pieces: why the result is several, in words for this operation",
      "type": "string"
    },
    "pieces": {
      "description": "present when the result is a group of pieces: how many",
      "type": "integer"
    },
    "result": {
      "description": "the result node: one object, or a group when the result is several pieces (a Union of operands that only touch, an Intersect of several overlaps)",
      "type": "string"
    },
    "tidied": {
      "description": "present only when the boolean's cut left faces narrower than feature_min (0.1 µm): it merged them into their neighbors, moving no point farther than twice feature_min, or kept them when merging could not give a valid solid. Several booleans in one command sum",
      "properties": {
        "faces_split": {
          "description": "faces split into flat triangles because a moved point bent them",
          "minimum": 0,
          "type": "integer"
        },
        "feature_min": {
          "description": "meters: 1e-7",
          "type": "number"
        },
        "max_move": {
          "description": "meters, at most twice feature_min",
          "minimum": 0,
          "type": "number"
        },
        "points_moved": {
          "minimum": 0,
          "type": "integer"
        },
        "sites": {
          "description": "one point per place something was merged, the first 16: world coordinates, except where the boolean ran in a definition's own geometry (a push_pull on a definition member, a rejoin of a definition's pieces), which reports the definition's coordinates",
          "items": {
            "items": {
              "type": "number"
            },
            "maxItems": 3,
            "minItems": 3,
            "type": "array"
          },
          "maxItems": 16,
          "type": "array"
        },
        "sites_total": {
          "minimum": 0,
          "type": "integer"
        },
        "slivers_kept": {
          "description": "faces under feature_min the result still holds",
          "minimum": 0,
          "type": "integer"
        },
        "slivers_merged": {
          "description": "faces under feature_min the merge removed",
          "minimum": 0,
          "type": "integer"
        }
      },
      "required": [
        "slivers_merged",
        "slivers_kept",
        "points_moved",
        "max_move",
        "faces_split",
        "sites",
        "sites_total",
        "feature_min"
      ],
      "type": "object"
    },
    "unlinked": {
      "description": "present when unlink: true split placements off: the placements exploded",
      "items": {
        "type": "string"
      },
      "type": "array"
    }
  },
  "required": [
    "result"
  ],
  "type": "object"
}
```

**Refusals:**

- `boolean_needs_two` — Select at least two objects to combine.
- `boolean_operand_has_instance` — Combining can't consume a component instance — its geometry is shared with every copy. Explode the instance (or Make Unique, then Explode) first.
- `boolean_operand_not_solid` — Something in that selection isn't solid, so it can't be combined. To make it solid, select it and choose Object ▸ Make Solid…
- `boolean_operand_empty` — That selection has no solids to combine. Pick a solid object or a group of solids.
- `grouped_operand` — This operation can't target an object inside a group. Ungroup it, or leave the group context, first.
- `degenerate_contact` — The objects only touch, or graze each other along an edge or at a corner, so there is no clean solid to make. Nudge one object a little and try again.
- `non_planar_input` — One of these objects has a face that isn't flat enough to combine.
- `degenerate_input` — One of these objects has a face with no area. Use Model Health ▸ Remove degenerate faces first.
- `operand_face_not_flat` — One of these objects has a face that isn't flat enough to cut. Some imported models have them. Try the cut on a different part of the object, or export the model again from the program it came from with its faces as triangles.
- `arrangement_failed` — Hew couldn't work out a clean result where these two objects meet. Move one of them a little and try again. If it keeps happening, please send a bug report with Help ▸ Report Bug.
- `result_too_thin` — The cut passes so close to a corner or edge that it would leave a piece too thin to keep. Move one of the objects a tiny bit (a hundredth of a millimeter is enough) and try again.
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_group` — That group is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_instance` — That component instance is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_entity`
- `unknown_occurrence`
- `unknown_component` — That component is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `explode_session_scope` — That isn't available while a group or component is open for editing. Exit it first, then try again.
- `face_not_flat` — That shape is too far from the origin, or would be stretched too far, for its faces to stay flat, so it was refused. Try moving it closer to the origin, or use a smaller change.
- `would_unlink`
- `unknown_material` — That material is no longer in the palette. Pick another swatch.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

## hew.tag

### `hew.tag.assign`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Assign a tag to nodes. A new tag is registered, which records no undo entry (§6.4).

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "id": {
      "type": "string"
    },
    "ids": {
      "description": "A list of ids, each acted on in order, all or nothing; give `id` or `ids`, not both.",
      "items": {
        "type": "string"
      },
      "minItems": 1,
      "type": "array"
    },
    "path": {
      "items": {
        "type": "string"
      },
      "minItems": 1,
      "type": "array"
    },
    "remove": {
      "type": "boolean"
    }
  },
  "required": [
    "path"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `unknown_object` — That object is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_group` — That group is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `unknown_instance` — That component instance is no longer there. The model changed since its id was read. Query the model again and use a current id.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.tag.create`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Register a tag path. Registry-state: records no undo entry (§6.4).

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "hidden": {
      "type": "boolean"
    },
    "path": {
      "items": {
        "type": "string"
      },
      "minItems": 1,
      "type": "array"
    }
  },
  "required": [
    "path"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "tag": {
      "type": "string"
    }
  },
  "required": [
    "tag"
  ],
  "type": "object"
}
```

**Refusals:** none.

### `hew.tag.delete`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Delete a tag path, unassigning it everywhere.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "path": {
      "items": {
        "type": "string"
      },
      "minItems": 1,
      "type": "array"
    }
  },
  "required": [
    "path"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `unknown_tag` — That tag doesn't exist in this model. Check the tag name and try again.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.tag.rename`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Rename a tag path (and every tag nested under it), keeping its identity.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "new_path": {
      "items": {
        "type": "string"
      },
      "minItems": 1,
      "type": "array"
    },
    "path": {
      "items": {
        "type": "string"
      },
      "minItems": 1,
      "type": "array"
    }
  },
  "required": [
    "path",
    "new_path"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `unknown_tag` — That tag doesn't exist in this model. Check the tag name and try again.
- `duplicate_tag` — A tag with that name already exists. Choose a different name.
- `invalid_tag_path` — That isn't a valid tag name — it can't be empty, and a tag can't be moved inside itself.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.

### `hew.tag.set_visible`

- **Version:** 1
- **Tier:** Standard
- **Class:** model-mutating
- **Served:** kernel
- **Permission:** model.write

Toggle a tag's visibility. Registry-state: records no undo entry (§6.4).

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "path": {
      "items": {
        "type": "string"
      },
      "minItems": 1,
      "type": "array"
    },
    "visible": {
      "type": "boolean"
    }
  },
  "required": [
    "path",
    "visible"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:** none.

## hew.ui

### `hew.ui.ask`

- **Version:** 1
- **Tier:** Standard
- **Class:** solitary
- **Served:** host
- **Permission:** always

Ask the person to fill in a short form, shown by Hew under the plugin's name. The answer is the values by field id, or cancelled. Needs no permission and no open window. One form at a time per plugin. Any other caller is refused host_capability_missing.

> **Preview.** Part of the preview feature Plugins (`plugins`). Only a preview build serves it; a production build leaves it out of every listing and refuses it with `preview_only`.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "buttons": {
      "description": "[accept, cancel] labels",
      "items": {
        "maxLength": 32,
        "minLength": 1,
        "type": "string"
      },
      "maxItems": 2,
      "minItems": 2,
      "type": "array"
    },
    "fields": {
      "items": {
        "additionalProperties": false,
        "properties": {
          "default": {
            "description": "true or false for check; text for text; a number for number and length (length in meters); one of the options for select",
            "type": [
              "boolean",
              "string",
              "number"
            ]
          },
          "id": {
            "description": "lowercase letters, digits and hyphens; names the value in the result",
            "maxLength": 64,
            "minLength": 1,
            "type": "string"
          },
          "kind": {
            "enum": [
              "check",
              "text",
              "number",
              "length",
              "select"
            ],
            "type": "string"
          },
          "label": {
            "maxLength": 64,
            "minLength": 1,
            "type": "string"
          },
          "max": {
            "description": "number and length only",
            "type": "number"
          },
          "min": {
            "description": "number and length only",
            "type": "number"
          },
          "options": {
            "description": "select only, and required there",
            "items": {
              "maxLength": 64,
              "minLength": 1,
              "type": "string"
            },
            "maxItems": 64,
            "minItems": 1,
            "type": "array"
          },
          "placeholder": {
            "description": "text, number and length only",
            "maxLength": 64,
            "type": "string"
          },
          "step": {
            "description": "number and length only; above zero",
            "type": "number"
          }
        },
        "required": [
          "id",
          "kind",
          "label"
        ],
        "type": "object"
      },
      "maxItems": 16,
      "type": "array"
    },
    "title": {
      "maxLength": 64,
      "minLength": 1,
      "type": "string"
    }
  },
  "required": [
    "title",
    "fields"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "oneOf": [
    {
      "additionalProperties": false,
      "properties": {
        "values": {
          "description": "one value per field, by id; a length is in meters",
          "type": "object"
        }
      },
      "required": [
        "values"
      ],
      "type": "object"
    },
    {
      "additionalProperties": false,
      "properties": {
        "cancelled": {
          "enum": [
            true
          ],
          "type": "boolean"
        }
      },
      "required": [
        "cancelled"
      ],
      "type": "object"
    }
  ]
}
```

**Refusals:**

- `host_capability_missing`
- `request_pending`
- `dry_run_host_command`

### `hew.ui.close`

- **Version:** 1
- **Tier:** Standard
- **Class:** solitary
- **Served:** host
- **Permission:** always

Close one of this plugin's windows. Needs no permission. Not available in Shop Mode. Any other caller is refused host_capability_missing.

> **Preview.** Part of the preview feature Plugins (`plugins`). Only a preview build serves it; a production build leaves it out of every listing and refuses it with `preview_only`.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "window": {
      "description": "a window id from the manifest's contributes.windows",
      "maxLength": 64,
      "minLength": 1,
      "type": "string"
    }
  },
  "required": [
    "window"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "closed": {
      "description": "false when the window was not open",
      "type": "boolean"
    }
  },
  "required": [
    "closed"
  ],
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`
- `not_available_in_shop`
- `unknown_window`
- `dry_run_host_command`

### `hew.ui.open`

- **Version:** 1
- **Tier:** Standard
- **Class:** solitary
- **Served:** host
- **Permission:** always

Open one of this plugin's windows. A window that is already open is brought to the front and given the new params. Needs no permission. Not available in Shop Mode. Any other caller is refused host_capability_missing.

> **Preview.** Part of the preview feature Plugins (`plugins`). Only a preview build serves it; a production build leaves it out of every listing and refuses it with `preview_only`.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "params": {
      "description": "any JSON value, given to the window's page; at most 65536 characters as JSON text"
    },
    "window": {
      "description": "a window id from the manifest's contributes.windows",
      "maxLength": 64,
      "minLength": 1,
      "type": "string"
    }
  },
  "required": [
    "window"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`
- `not_available_in_shop`
- `unknown_window`
- `dry_run_host_command`

### `hew.ui.open_url`

- **Version:** 1
- **Tier:** Standard
- **Class:** solitary
- **Served:** host
- **Permission:** always

Ask the person to open a web page in their browser. Hew shows the whole address and the person confirms each time, so no permission is needed. Only right after the person used one of this plugin's actions or acted in one of its windows, only http and https addresses, at most 2048 characters. Not available in Shop Mode. Any other caller is refused host_capability_missing.

> **Preview.** Part of the preview feature Plugins (`plugins`). Only a preview build serves it; a production build leaves it out of every listing and refuses it with `preview_only`.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "url": {
      "description": "an http or https address of at most 2048 characters",
      "minLength": 1,
      "type": "string"
    }
  },
  "required": [
    "url"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "opened": {
      "description": "false when the person canceled",
      "type": "boolean"
    }
  },
  "required": [
    "opened"
  ],
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`
- `not_available_in_shop`
- `url_scheme_refused`
- `url_too_long`
- `no_user_activation`
- `request_pending`
- `dry_run_host_command`

### `hew.ui.sheet.refresh`

- **Version:** 1
- **Tier:** Standard
- **Class:** solitary
- **Served:** host
- **Permission:** always

Ask Hew to read one of this plugin's Shop Mode lists (contributes.sheets) again. The list's rows command is asked after a short pause, and only when that list is open; several calls close together make one ask. Answers {} for a sheet the manifest declares, whether or not it is open, and in the editor, which draws no sheets. Needs no permission. Works in Shop Mode. Any other caller is refused host_capability_missing.

> **Preview.** Part of the preview feature Plugins (`plugins`). Only a preview build serves it; a production build leaves it out of every listing and refuses it with `preview_only`.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "sheet": {
      "description": "a sheet id from the manifest's contributes.sheets",
      "maxLength": 64,
      "minLength": 1,
      "type": "string"
    }
  },
  "required": [
    "sheet"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`
- `unknown_sheet`
- `dry_run_host_command`

### `hew.ui.toast`

- **Version:** 1
- **Tier:** Standard
- **Class:** solitary
- **Served:** host
- **Permission:** always

Show a short message from this plugin, under the plugin's name. Needs no permission. A plugin may show at most 5 in 10 seconds; repeats are combined. Any other caller is refused host_capability_missing.

> **Preview.** Part of the preview feature Plugins (`plugins`). Only a preview build serves it; a production build leaves it out of every listing and refuses it with `preview_only`.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "kind": {
      "description": "info when left out",
      "enum": [
        "info",
        "warning",
        "error"
      ],
      "type": "string"
    },
    "text": {
      "maxLength": 200,
      "minLength": 1,
      "type": "string"
    }
  },
  "required": [
    "text"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`
- `dry_run_host_command`

### `hew.ui.window.focus`

- **Version:** 1
- **Tier:** Standard
- **Class:** solitary
- **Served:** host
- **Permission:** always

Bring one of this plugin's open windows to the front. Needs no permission. Not available in Shop Mode. Any other caller is refused host_capability_missing.

> **Preview.** Part of the preview feature Plugins (`plugins`). Only a preview build serves it; a production build leaves it out of every listing and refuses it with `preview_only`.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "window": {
      "description": "a window id from the manifest's contributes.windows",
      "maxLength": 64,
      "minLength": 1,
      "type": "string"
    }
  },
  "required": [
    "window"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`
- `not_available_in_shop`
- `unknown_window`
- `window_not_open`
- `dry_run_host_command`

### `hew.ui.window.set`

- **Version:** 1
- **Tier:** Standard
- **Class:** solitary
- **Served:** host
- **Permission:** always

Resize, move or retitle one of this plugin's open windows. Hew keeps the window inside its own window and no smaller than its minimum, and the title bar always shows the plugin's name. Needs no permission. Not available in Shop Mode. Any other caller is refused host_capability_missing.

> **Preview.** Part of the preview feature Plugins (`plugins`). Only a preview build serves it; a production build leaves it out of every listing and refuses it with `preview_only`.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "position": {
      "description": "[x, y] in CSS pixels from the viewport's corner, or \"center\"",
      "oneOf": [
        {
          "enum": [
            "center"
          ],
          "type": "string"
        },
        {
          "items": {
            "maximum": 100000,
            "minimum": -100000,
            "type": "number"
          },
          "maxItems": 2,
          "minItems": 2,
          "type": "array"
        }
      ]
    },
    "size": {
      "description": "[width, height] in CSS pixels, or \"default\" for the manifest's default size",
      "oneOf": [
        {
          "enum": [
            "default"
          ],
          "type": "string"
        },
        {
          "items": {
            "maximum": 4096,
            "minimum": 1,
            "type": "integer"
          },
          "maxItems": 2,
          "minItems": 2,
          "type": "array"
        }
      ]
    },
    "title": {
      "maxLength": 64,
      "minLength": 1,
      "type": "string"
    },
    "window": {
      "description": "a window id from the manifest's contributes.windows",
      "maxLength": 64,
      "minLength": 1,
      "type": "string"
    }
  },
  "required": [
    "window"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`
- `not_available_in_shop`
- `unknown_window`
- `window_not_open`
- `dry_run_host_command`

## hew.view

### `hew.view.camera`

- **Version:** 1
- **Tier:** Standard
- **Class:** solitary
- **Served:** host
- **Permission:** view

Set the live desktop viewport's camera. A host effect on the view, not a document edit (mutates_document = false: never recorded, never resyncs the document). Headless clients pass a camera per hew.view.snapshot call instead.

**Params schema:**

```json
{
  "additionalProperties": false,
  "description": "exactly one of camera or view is required",
  "properties": {
    "camera": {
      "additionalProperties": false,
      "description": "mutually exclusive with view; identical vocabulary to hew.view.snapshot's camera",
      "properties": {
        "eye": {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        },
        "fov_deg": {
          "description": "perspective only; defaults to 35",
          "type": "number"
        },
        "parallel_height": {
          "description": "the height the view spans at the target, meters (what a parallel view frames); defaults to what the perspective view spans there",
          "type": "number"
        },
        "projection": {
          "enum": [
            "perspective",
            "parallel"
          ],
          "type": "string"
        },
        "target": {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        },
        "up": {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        }
      },
      "required": [
        "eye",
        "target"
      ],
      "type": "object"
    },
    "view": {
      "description": "a named standard view; mutually exclusive with camera",
      "enum": [
        "iso",
        "front",
        "back",
        "left",
        "right",
        "top",
        "bottom"
      ],
      "type": "string"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`

### `hew.view.clear_isolation`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** host
- **Permission:** view

End the live viewport's isolation; a no-op when nothing is isolated.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`

### `hew.view.enter`

- **Version:** 1
- **Tier:** Standard
- **Class:** solitary
- **Served:** host
- **Permission:** view

Converge the user's window onto a node, opening group and component sessions level by level and falling back to the in-context entry for an instance a session cannot take (unevenly scaled, or placed in a group elsewhere; a mirrored instance opens a session like any other), then select it. Give exactly one of id (an object, group, or instance in the world) or path (instances outermost first, ending at the leaf). The call answers after the window has acted on it: an empty result when it entered (the outcome arrives as context_changed, and hew.query.context reports the stack and fallback afterward), or a refusal naming why when the window declined, with the window put back where it was. Acts on the user's window, so it is solitary: it runs alone or as the only command of a transaction. Distinct from hew.context.enter, which scopes a plugin's own edits.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "id": {
      "description": "a world object, group, or instance",
      "type": "string"
    },
    "path": {
      "description": "an occurrence path: instances outermost first, the last element the node to enter",
      "items": {
        "type": "string"
      },
      "minItems": 1,
      "type": "array"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `unknown_occurrence`
- `gesture_in_progress`
- `nested_component_in_context` — This nested component can't open for editing here — its placement is unevenly scaled or inside a group. Explode the instance, or make it unique, to edit its parts.
- `locked_node` — Locked. Unlock it to change it.
- `newer_node` — This needs the Hew release named in `detail.since` or later to change. Update Hew to edit it.
- `enter_refused` — Hew couldn't open that for editing.
- `host_capability_missing`

### `hew.view.exit`

- **Version:** 1
- **Tier:** Standard
- **Class:** solitary
- **Served:** host
- **Permission:** view

Pop the user's innermost editing context, a fallback entry or a session frame. The outcome arrives as context_changed.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `gesture_in_progress`
- `nothing_to_exit`
- `host_capability_missing`

### `hew.view.exit_all`

- **Version:** 1
- **Tier:** Standard
- **Class:** solitary
- **Served:** host
- **Permission:** view

Close every editing context in the user's window, back to the top level. The outcome arrives as context_changed.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `gesture_in_progress`
- `host_capability_missing`

### `hew.view.hidden`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** kernel
- **Permission:** view

What is hidden: the hidden objects, groups, and instances, the hidden tags, and the live viewport's isolation (null when nothing is isolated or the host has no viewport).

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "hidden": {
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "isolated": {
      "oneOf": [
        {
          "items": {
            "oneOf": [
              {
                "description": "an object, group, or instance id",
                "type": "string"
              },
              {
                "additionalProperties": false,
                "properties": {
                  "instance": {
                    "description": "an instance that places it",
                    "type": "string"
                  },
                  "object": {
                    "description": "a definition member object",
                    "type": "string"
                  }
                },
                "required": [
                  "object",
                  "instance"
                ],
                "type": "object"
              }
            ]
          },
          "type": "array"
        },
        {
          "type": "null"
        }
      ]
    },
    "tags_hidden": {
      "items": {
        "type": "string"
      },
      "type": "array"
    }
  },
  "required": [
    "hidden",
    "tags_hidden",
    "isolated"
  ],
  "type": "object"
}
```

**Refusals:** none.

### `hew.view.hide`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** kernel
- **Permission:** view

Hide objects, groups, and component instances. View state: saved with the document, never undoable. Tags hide through hew.tag.set_visible.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "id": {
      "description": "The same as `ids`; give one of the two, not both.",
      "type": "string"
    },
    "ids": {
      "items": {
        "type": "string"
      },
      "type": "array"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "hidden": {
      "description": "every hidden object, group, and instance",
      "items": {
        "type": "string"
      },
      "type": "array"
    }
  },
  "required": [
    "hidden"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `not_a_node`

### `hew.view.isolate`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** host
- **Permission:** view

Show only the named objects, groups, instances, or definition members (each with an instance that places it) in the live viewport, and frame them. View-only: nothing in the document changes.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "id": {
      "description": "The same as `ids`; give one of the two, not both.",
      "oneOf": [
        {
          "description": "an object, group, or instance id",
          "type": "string"
        },
        {
          "additionalProperties": false,
          "properties": {
            "instance": {
              "description": "an instance that places it",
              "type": "string"
            },
            "object": {
              "description": "a definition member object",
              "type": "string"
            }
          },
          "required": [
            "object",
            "instance"
          ],
          "type": "object"
        }
      ]
    },
    "ids": {
      "items": {
        "oneOf": [
          {
            "description": "an object, group, or instance id",
            "type": "string"
          },
          {
            "additionalProperties": false,
            "properties": {
              "instance": {
                "description": "an instance that places it",
                "type": "string"
              },
              "object": {
                "description": "a definition member object",
                "type": "string"
              }
            },
            "required": [
              "object",
              "instance"
            ],
            "type": "object"
          }
        ]
      },
      "maxItems": 10000,
      "minItems": 1,
      "type": "array"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "isolated": {
      "items": {
        "oneOf": [
          {
            "description": "an object, group, or instance id",
            "type": "string"
          },
          {
            "additionalProperties": false,
            "properties": {
              "instance": {
                "description": "an instance that places it",
                "type": "string"
              },
              "object": {
                "description": "a definition member object",
                "type": "string"
              }
            },
            "required": [
              "object",
              "instance"
            ],
            "type": "object"
          }
        ]
      },
      "type": "array"
    }
  },
  "required": [
    "isolated"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `host_capability_missing`

### `hew.view.line_drawing`

- **Version:** 1
- **Tier:** Standard
- **Class:** solitary
- **Served:** host
- **Permission:** model.read

Hidden-line drawing of the visible document, or of a selection, from a camera (crates/hlr), served identically in the app and in hew-cli: hard edges, curved-wall silhouettes, section-cut outlines, optionally dashed hidden lines — as a true-size SVG at a drawing scale (inline or written to path), or as raw segments in view-plane meters.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "camera": {
      "description": "identical vocabulary to hew.view.snapshot's camera; mutually exclusive with view and scene",
      "type": "object"
    },
    "format": {
      "description": "defaults to svg",
      "enum": [
        "svg",
        "segments"
      ],
      "type": "string"
    },
    "include_hidden": {
      "description": "defaults to false; when true, hidden pieces are returned too (kind \"hidden\", dashed in SVG)",
      "type": "boolean"
    },
    "include_soft": {
      "description": "defaults to false; when true, non-silhouette curved-wall facet seams are returned (kind \"soft\")",
      "type": "boolean"
    },
    "path": {
      "description": "svg only: write the file here instead of returning it inline (hosts with filesystem access)",
      "type": "string"
    },
    "scale": {
      "description": "svg only: paper/model drawing scale, defaults to 1 (full size); the SVG's width/height are millimeters at that scale",
      "type": "number"
    },
    "scene": {
      "description": "a Scene's id: its camera and hidden sets, as hew.view.snapshot",
      "type": "string"
    },
    "scope": {
      "default": "all",
      "description": "all (the default) takes every leaf under the target; own takes a container's direct objects and its groups' objects, never a nested instance's members. On an object both are the same",
      "enum": [
        "own",
        "all"
      ],
      "type": "string"
    },
    "selection": {
      "description": "draw only these: node ids, occurrence locators {path}, or a definition's cmp_ id (its leaves at the identity pose)",
      "items": {
        "oneOf": [
          {
            "type": "string"
          },
          {
            "additionalProperties": false,
            "properties": {
              "path": {
                "items": {
                  "type": "string"
                },
                "minItems": 1,
                "type": "array"
              }
            },
            "required": [
              "path"
            ],
            "type": "object"
          }
        ]
      },
      "minItems": 1,
      "type": "array"
    },
    "view": {
      "description": "a named standard view (parallel projection); mutually exclusive with camera and scene",
      "enum": [
        "iso",
        "front",
        "back",
        "left",
        "right",
        "top",
        "bottom"
      ],
      "type": "string"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "properties": {
    "bounds": {
      "description": "[min_x, min_y, max_x, max_y] in view-plane meters; null when empty",
      "items": {
        "type": "number"
      },
      "maxItems": 4,
      "minItems": 4,
      "type": "array"
    },
    "count": {
      "type": "integer"
    },
    "ids": {
      "description": "public id of the entity each segment belongs to",
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "kinds": {
      "items": {
        "enum": [
          "hard",
          "silhouette",
          "soft",
          "section",
          "hidden"
        ],
        "type": "string"
      },
      "type": "array"
    },
    "path": {
      "description": "format svg with path",
      "type": "string"
    },
    "segments": {
      "description": "format segments: [ax, ay, bx, by] in view-plane meters, y up, origin at the camera target",
      "items": {
        "items": {
          "type": "number"
        },
        "maxItems": 4,
        "minItems": 4,
        "type": "array"
      },
      "type": "array"
    },
    "svg": {
      "description": "format svg without path",
      "type": "string"
    }
  },
  "required": [
    "count"
  ],
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`
- `nothing_to_render`
- `too_complex`
- `save_failed`
- `unknown_scene` — That Scene no longer exists — it may have been deleted.
- `unknown_entity`
- `unknown_occurrence`
- `too_many_occurrences` — This model has more placed parts than Hew can list at once.

### `hew.view.show`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** kernel
- **Permission:** view

Show hidden objects, groups, and component instances again.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "id": {
      "description": "The same as `ids`; give one of the two, not both.",
      "type": "string"
    },
    "ids": {
      "items": {
        "type": "string"
      },
      "type": "array"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "hidden": {
      "description": "every hidden object, group, and instance",
      "items": {
        "type": "string"
      },
      "type": "array"
    }
  },
  "required": [
    "hidden"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `not_a_node`

### `hew.view.show_all`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** kernel
- **Permission:** view

Show every hidden object, group, and component instance. Hidden tags stay hidden.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "hidden": {
      "items": {
        "type": "string"
      },
      "maxItems": 0,
      "type": "array"
    }
  },
  "required": [
    "hidden"
  ],
  "type": "object"
}
```

**Refusals:** none.

### `hew.view.snapshot`

- **Version:** 1
- **Tier:** Standard
- **Class:** solitary
- **Served:** host
- **Permission:** model.read

Render the attached document to PNG, rendered by the host's software rasterizer, identically in the app and in hew-cli, optionally of a selection on a transparent background — bytes base64 by default, or a path on hosts with filesystem access.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "background": {
      "description": "\"transparent\", #rrggbb, or #rrggbbaa; the fill of pixels no surface touches (defaults to the rasterizer's light gray). The id, depth, and normals passes are unaffected.",
      "type": "string"
    },
    "camera": {
      "additionalProperties": false,
      "description": "mutually exclusive with view",
      "properties": {
        "eye": {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        },
        "fov_deg": {
          "description": "perspective only; defaults to 35",
          "type": "number"
        },
        "parallel_height": {
          "description": "the height the view spans at the target, meters (what a parallel view frames); defaults to what the perspective view spans there",
          "type": "number"
        },
        "projection": {
          "enum": [
            "perspective",
            "parallel"
          ],
          "type": "string"
        },
        "target": {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        },
        "up": {
          "items": {
            "type": "number"
          },
          "maxItems": 3,
          "minItems": 3,
          "type": "array"
        }
      },
      "required": [
        "eye",
        "target"
      ],
      "type": "object"
    },
    "depth_bits": {
      "description": "bits per pixel of the depth PNG (default 8); only with include_depth",
      "enum": [
        8,
        16
      ],
      "type": "integer"
    },
    "height": {
      "description": "defaults to 512; out-of-range values are clamped, not refused",
      "maximum": 2048,
      "minimum": 16,
      "type": "integer"
    },
    "include_depth": {
      "description": "defaults to false; when true, also returns a depth pass as a grayscale PNG — NEAR is WHITE, background 0 — with depth_near/depth_far (meters from the eye along the view axis) so absolute depth is recoverable: depth = depth_far - (v - 1) / (max - 1) * (depth_far - depth_near), max = 255 or 65535. The conditioning input depth-aware image models expect",
      "type": "boolean"
    },
    "include_ids": {
      "description": "defaults to false; when true, also returns a per-pixel id-buffer and its palette",
      "type": "boolean"
    },
    "include_normals": {
      "description": "defaults to false; when true, also returns a camera-space normals pass as an RGB PNG: (n * 0.5 + 0.5) * 255 per axis, x right, y up, z toward the viewer, background (128, 128, 255)",
      "type": "boolean"
    },
    "orient": {
      "default": "world",
      "description": "part renders the one selection root in its part frame: the named view (iso when none) means the frame's axes, front looking along the frame's +y, top along -z, right along -x. Needs a selection of exactly one entity and no camera",
      "enum": [
        "world",
        "part"
      ],
      "type": "string"
    },
    "path": {
      "description": "when given, the PNG is written here instead of returned inline, honored by hosts with filesystem access and refused typed elsewhere (mirrors hew.doc.export)",
      "type": "string"
    },
    "scene": {
      "description": "a Scene's id: renders through its resolved camera and hidden sets (Document::resolve_scene) instead of the document's own — falls back to the usual cameraless resolution when the Scene captures no camera. Mutually exclusive with camera and view. The Scene's section plane, if any, is NOT rendered headlessly at 1.0.",
      "type": "string"
    },
    "scope": {
      "default": "all",
      "description": "all (the default) takes every leaf under the target; own takes a container's direct objects and its groups' objects, never a nested instance's members. On an object both are the same",
      "enum": [
        "own",
        "all"
      ],
      "type": "string"
    },
    "selection": {
      "description": "render only these: node ids, occurrence locators {path}, or a definition's cmp_ id (its members at the identity pose, one picture however many times it is placed). With no camera or view the camera is a fitted isometric over the selection, never the document's saved camera; view fits that standard view to the selection. Mutually exclusive with scene.",
      "items": {
        "oneOf": [
          {
            "type": "string"
          },
          {
            "additionalProperties": false,
            "properties": {
              "path": {
                "items": {
                  "type": "string"
                },
                "minItems": 1,
                "type": "array"
              }
            },
            "required": [
              "path"
            ],
            "type": "object"
          }
        ]
      },
      "minItems": 1,
      "type": "array"
    },
    "transparency": {
      "description": "defaults to false; when true, a surface whose material has alpha below 255 is blended over what lies behind it, edges included. The id, depth, and normals passes still report the nearest surface, see-through or not. Texture alpha is not sampled",
      "type": "boolean"
    },
    "view": {
      "description": "a named standard view fitted to the scene bounding box; mutually exclusive with camera and scene",
      "enum": [
        "iso",
        "front",
        "back",
        "left",
        "right",
        "top",
        "bottom"
      ],
      "type": "string"
    },
    "width": {
      "description": "defaults to 512; out-of-range values are clamped, not refused",
      "maximum": 2048,
      "minimum": 16,
      "type": "integer"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "description": "two shapes depending on whether path was given: bytes base64 inline (default), or a path plus a sidecar path for each extra pass asked for (id-buffer, depth, normals)",
  "properties": {
    "depth_bits": {
      "description": "with a depth pass: 8 or 16",
      "type": "integer"
    },
    "depth_far": {
      "description": "with a depth pass: the farthest drawn surface",
      "type": "number"
    },
    "depth_near": {
      "description": "with a depth pass: meters from the eye, along the view axis, of the nearest drawn surface",
      "type": "number"
    },
    "depth_path": {
      "description": "present only when include_depth and path were both given: \"<path>.depth.png\"",
      "type": "string"
    },
    "depth_png_base64": {
      "description": "present only when include_depth was true and path was not given",
      "type": "string"
    },
    "height": {
      "type": "integer"
    },
    "id_buffer_base64": {
      "description": "present only when include_ids was true and path was not given: u16 little-endian per pixel, index into id_palette (0 = background)",
      "type": "string"
    },
    "id_buffer_path": {
      "description": "present only when include_ids and path were both given: \"<path>.ids.bin\", the same u16 little-endian per-pixel encoding written to disk",
      "type": "string"
    },
    "id_palette": {
      "description": "public ids; id_palette[i] is what the id-buffer (inline or on disk) reports as index i+1",
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "normals_path": {
      "description": "present only when include_normals and path were both given: \"<path>.normals.png\"",
      "type": "string"
    },
    "normals_png_base64": {
      "description": "present only when include_normals was true and path was not given",
      "type": "string"
    },
    "path": {
      "description": "present only when path was given: echoes it back",
      "type": "string"
    },
    "png_base64": {
      "description": "present only when path was not given",
      "type": "string"
    },
    "undecodable_textures": {
      "description": "present only when a drawn material's texture image cannot be read: the names of those materials, whose faces are drawn in the material's plain color",
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "width": {
      "type": "integer"
    }
  },
  "required": [
    "width",
    "height"
  ],
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`
- `nothing_to_render`
- `save_failed`
- `unknown_entity`
- `unknown_occurrence`
- `unknown_scene` — That Scene no longer exists — it may have been deleted.
- `too_many_occurrences` — This model has more placed parts than Hew can list at once.
- `no_part_frame` — That part has no faces to measure.

### `hew.view.units`

- **Version:** 1
- **Tier:** Standard
- **Class:** solitary
- **Served:** host
- **Permission:** view

Set the app's displayed length-unit format (app/src/settings/units.ts's LengthFormat) — an app-level display PREFERENCE, never document state or file-format data.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "format": {
      "description": "metric: m, cm, mm; imperial: arch (feet+inches, e.g. 5' 3-1/8\"), frac_in (fractional inches), dec_in (decimal inches)",
      "enum": [
        "m",
        "cm",
        "mm",
        "arch",
        "frac_in",
        "dec_in"
      ],
      "type": "string"
    }
  },
  "required": [
    "format"
  ],
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`

### `hew.view.zoom_extents`

- **Version:** 1
- **Tier:** Standard
- **Class:** solitary
- **Served:** host
- **Permission:** view

Frame all visible geometry in the live viewport (View > Zoom Extents). A view effect, not a document edit (mutates_document = false).

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {},
  "type": "object"
}
```

**Refusals:**

- `host_capability_missing`

### `hew.view.zoom_to`

- **Version:** 1
- **Tier:** Standard
- **Class:** read-only
- **Served:** host
- **Permission:** view

Frame the named entities in the live viewport. padding widens the box on every side by that fraction of its largest extent (default 0.1). Answers the box before padding.

**Params schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "id": {
      "description": "The same as `ids`; give one of the two, not both.",
      "type": "string"
    },
    "ids": {
      "items": {
        "type": "string"
      },
      "type": "array"
    },
    "padding": {
      "description": "defaults to 0.1",
      "maximum": 2,
      "minimum": 0,
      "type": "number"
    }
  },
  "type": "object"
}
```

**Result schema:**

```json
{
  "additionalProperties": false,
  "properties": {
    "max": {
      "items": {
        "type": "number"
      },
      "maxItems": 3,
      "minItems": 3,
      "type": "array"
    },
    "min": {
      "items": {
        "type": "number"
      },
      "maxItems": 3,
      "minItems": 3,
      "type": "array"
    }
  },
  "required": [
    "min",
    "max"
  ],
  "type": "object"
}
```

**Refusals:**

- `unknown_entity`
- `nothing_to_frame`
- `host_capability_missing`

