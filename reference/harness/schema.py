"""Small fail-closed JSON Schema validator for the reference schemas.

The validator supports only the draft 2020-12 keywords used by the tracked
reference schemas. Unknown keywords, external references, unknown formats, and
invalid schemas raise instead of being ignored.
"""

from __future__ import annotations

import datetime as _datetime
import math
import re
from pathlib import Path
from typing import Any
from urllib.parse import unquote

try:
    from . import strict_json
except ImportError:  # pragma: no cover - direct module import path
    import strict_json


class SchemaError(ValueError):
    """Base error for schema definitions and validation failures."""


class SchemaDefinitionError(SchemaError):
    """Raised when a schema uses unsupported or malformed keywords."""


class SchemaValidationError(SchemaError):
    """Raised when an instance does not satisfy a schema."""

    def __init__(self, path: str, message: str) -> None:
        self.path = path
        self.message = message
        super().__init__(f"{path}: {message}")


_SUPPORTED_TYPES = {
    "object",
    "array",
    "string",
    "number",
    "integer",
    "boolean",
    "null",
}

_ANNOTATION_KEYWORDS = {
    "$schema",
    "$id",
    "$comment",
    "title",
    "description",
    "default",
    "examples",
}

_VALIDATION_KEYWORDS = {
    "$ref",
    "$defs",
    "type",
    "const",
    "enum",
    "required",
    "properties",
    "additionalProperties",
    "items",
    "minItems",
    "maxItems",
    "uniqueItems",
    "minLength",
    "maxLength",
    "pattern",
    "format",
    "minimum",
    "maximum",
    "oneOf",
    "anyOf",
    "allOf",
    "not",
}

_ALLOWED_KEYWORDS = _ANNOTATION_KEYWORDS | _VALIDATION_KEYWORDS

_DATETIME_RE = re.compile(
    r"^(?P<year>\d{4})-(?P<month>\d{2})-(?P<day>\d{2})"
    r"[Tt](?P<hour>\d{2}):(?P<minute>\d{2}):(?P<second>\d{2})"
    r"(?:\.(?P<fraction>\d+))?"
    r"(?P<tz>[Zz]|(?P<sign>[+-])(?P<tz_hour>\d{2}):(?P<tz_minute>\d{2}))$",
    re.ASCII,
)


def _path_for_property(path: str, key: str) -> str:
    if re.fullmatch(r"[A-Za-z_][A-Za-z0-9_-]*", key):
        return f"{path}.{key}"
    return f"{path}[{key!r}]"


def _schema_path(path: str, key: str) -> str:
    return f"{path}/{key}"


def _is_integer(value: Any) -> bool:
    if isinstance(value, bool):
        return False
    if isinstance(value, int):
        return True
    if isinstance(value, float):
        return math.isfinite(value) and value.is_integer()
    return False


def _is_number(value: Any) -> bool:
    if isinstance(value, bool):
        return False
    if isinstance(value, int):
        return True
    if isinstance(value, float):
        return math.isfinite(value)
    return False


def _json_equal(left: Any, right: Any) -> bool:
    if isinstance(left, bool) or isinstance(right, bool):
        return isinstance(left, bool) and isinstance(right, bool) and left is right
    if _is_number(left) or _is_number(right):
        if not (_is_number(left) and _is_number(right)):
            return False
        return left == right
    if type(left) is not type(right):
        return False
    if isinstance(left, list):
        return len(left) == len(right) and all(
            _json_equal(a, b) for a, b in zip(left, right)
        )
    if isinstance(left, dict):
        if left.keys() != right.keys():
            return False
        return all(_json_equal(left[key], right[key]) for key in left)
    return left == right


def _is_datetime(value: str) -> bool:
    if not isinstance(value, str):
        return False
    match = _DATETIME_RE.fullmatch(value)
    if match is None:
        return False
    try:
        _datetime.date(
            int(match.group("year")),
            int(match.group("month")),
            int(match.group("day")),
        )
    except ValueError:
        return False
    if int(match.group("hour")) > 23:
        return False
    if int(match.group("minute")) > 59:
        return False
    # RFC 3339 permits leap second 60 in the seconds field.
    if int(match.group("second")) > 60:
        return False
    if match.group("sign") is not None:
        if int(match.group("tz_hour")) > 23:
            return False
        if int(match.group("tz_minute")) > 59:
            return False
    return True


def _translate_pattern(pattern: str) -> str:
    # Python's '$' matches before a trailing newline without MULTILINE. JSON
    # Schema's ECMA '$' does not. Translate a terminal unescaped '$' to '\Z'.
    if pattern.endswith("$"):
        backslashes = 0
        index = len(pattern) - 2
        while index >= 0 and pattern[index] == "\\":
            backslashes += 1
            index -= 1
        if backslashes % 2 == 0:
            return pattern[:-1] + r"\Z"
    return pattern


def _compile_pattern(pattern: str, schema_path: str) -> re.Pattern[str]:
    try:
        return re.compile(_translate_pattern(pattern), re.ASCII)
    except re.error as exc:
        raise SchemaDefinitionError(
            f"{schema_path}: invalid regular expression {pattern!r}: {exc}"
        ) from exc


def resolve_local_ref(root: Any, ref: Any, *, schema_path: str = "#") -> Any:
    """Resolve a local JSON Pointer reference against a schema root."""
    if not isinstance(ref, str) or not ref.startswith("#"):
        raise SchemaDefinitionError(
            f"{schema_path}: $ref must be a local '#/...' reference: {ref!r}"
        )
    if ref == "#":
        return root
    if not ref.startswith("#/"):
        raise SchemaDefinitionError(
            f"{schema_path}: only local JSON Pointer $ref values are supported: {ref!r}"
        )
    fragment = unquote(ref[2:])
    current = root
    for raw_token in fragment.split("/"):
        token = raw_token.replace("~1", "/").replace("~0", "~")
        if isinstance(current, dict):
            if token not in current:
                raise SchemaDefinitionError(
                    f"{schema_path}: unresolved $ref {ref!r} at token {token!r}"
                )
            current = current[token]
            continue
        if isinstance(current, list):
            try:
                index = int(token)
            except ValueError as exc:
                raise SchemaDefinitionError(
                    f"{schema_path}: invalid array index {token!r} in $ref {ref!r}"
                ) from exc
            if index < 0 or index >= len(current):
                raise SchemaDefinitionError(
                    f"{schema_path}: array index out of range in $ref {ref!r}"
                )
            current = current[index]
            continue
        raise SchemaDefinitionError(
            f"{schema_path}: cannot traverse $ref {ref!r} through "
            f"{type(current).__name__}"
        )
    return current


def _check_schema(
    schema: Any,
    root: Any,
    *,
    schema_path: str,
    ref_stack: tuple[str, ...],
) -> None:
    if isinstance(schema, bool):
        return
    if not isinstance(schema, dict):
        raise SchemaDefinitionError(
            f"{schema_path}: schema must be an object or boolean, got "
            f"{type(schema).__name__}"
        )
    unknown = [key for key in schema if key not in _ALLOWED_KEYWORDS]
    if unknown:
        raise SchemaDefinitionError(
            f"{schema_path}: unsupported schema keyword(s): {', '.join(sorted(unknown))}"
        )

    if "$defs" in schema:
        defs = schema["$defs"]
        if not isinstance(defs, dict):
            raise SchemaDefinitionError(f"{schema_path}/$defs: must be an object")
        for name, subschema in defs.items():
            if not isinstance(name, str):
                raise SchemaDefinitionError(
                    f"{schema_path}/$defs: definition names must be strings"
                )
            _check_schema(
                subschema,
                root,
                schema_path=_schema_path(schema_path, f"$defs/{name}"),
                ref_stack=ref_stack,
            )

    if "$ref" in schema:
        ref = schema["$ref"]
        if not isinstance(ref, str):
            raise SchemaDefinitionError(f"{schema_path}: $ref must be a string")
        if ref in ref_stack:
            raise SchemaDefinitionError(
                f"{schema_path}: cyclic $ref is not supported: {ref!r}"
            )
        target = resolve_local_ref(root, ref, schema_path=schema_path)
        _check_schema(
            target,
            root,
            schema_path=f"{schema_path}->{ref}",
            ref_stack=ref_stack + (ref,),
        )

    if "type" in schema:
        schema_type = schema["type"]
        if isinstance(schema_type, str):
            types = [schema_type]
        elif isinstance(schema_type, list) and schema_type:
            types = schema_type
        else:
            raise SchemaDefinitionError(
                f"{schema_path}/type: must be a type string or non-empty list"
            )
        for item in types:
            if not isinstance(item, str) or item not in _SUPPORTED_TYPES:
                raise SchemaDefinitionError(
                    f"{schema_path}/type: unsupported or invalid type {item!r}"
                )

    if "const" in schema:
        try:
            strict_json.validate_json_value(schema["const"], path=f"{schema_path}/const")
        except strict_json.StrictJSONError as exc:
            raise SchemaDefinitionError(str(exc)) from exc

    if "enum" in schema:
        enum = schema["enum"]
        if not isinstance(enum, list) or not enum:
            raise SchemaDefinitionError(f"{schema_path}/enum: must be a non-empty list")
        for index, item in enumerate(enum):
            try:
                strict_json.validate_json_value(
                    item, path=f"{schema_path}/enum/{index}"
                )
            except strict_json.StrictJSONError as exc:
                raise SchemaDefinitionError(str(exc)) from exc

    if "required" in schema:
        required = schema["required"]
        if not isinstance(required, list) or any(
            not isinstance(key, str) for key in required
        ):
            raise SchemaDefinitionError(
                f"{schema_path}/required: must be a list of strings"
            )

    if "properties" in schema:
        properties = schema["properties"]
        if not isinstance(properties, dict):
            raise SchemaDefinitionError(f"{schema_path}/properties: must be an object")
        for key, subschema in properties.items():
            if not isinstance(key, str):
                raise SchemaDefinitionError(
                    f"{schema_path}/properties: property names must be strings"
                )
            _check_schema(
                subschema,
                root,
                schema_path=_schema_path(schema_path, f"properties/{key}"),
                ref_stack=ref_stack,
            )

    if "additionalProperties" in schema:
        additional = schema["additionalProperties"]
        if not isinstance(additional, (bool, dict)):
            raise SchemaDefinitionError(
                f"{schema_path}/additionalProperties: must be a boolean or schema"
            )
        if isinstance(additional, dict):
            _check_schema(
                additional,
                root,
                schema_path=_schema_path(schema_path, "additionalProperties"),
                ref_stack=ref_stack,
            )

    if "items" in schema:
        items = schema["items"]
        if not isinstance(items, (bool, dict)):
            raise SchemaDefinitionError(
                f"{schema_path}/items: tuple items are not supported; use one schema"
            )
        if isinstance(items, dict):
            _check_schema(
                items,
                root,
                schema_path=_schema_path(schema_path, "items"),
                ref_stack=ref_stack,
            )

    for keyword in ("minItems", "maxItems", "minLength", "maxLength"):
        if keyword in schema:
            value = schema[keyword]
            if not isinstance(value, int) or isinstance(value, bool) or value < 0:
                raise SchemaDefinitionError(
                    f"{schema_path}/{keyword}: must be a non-negative integer"
                )
    if "minItems" in schema and "maxItems" in schema:
        if schema["minItems"] > schema["maxItems"]:
            raise SchemaDefinitionError(
                f"{schema_path}: minItems cannot exceed maxItems"
            )
    if "minLength" in schema and "maxLength" in schema:
        if schema["minLength"] > schema["maxLength"]:
            raise SchemaDefinitionError(
                f"{schema_path}: minLength cannot exceed maxLength"
            )

    if "uniqueItems" in schema and not isinstance(schema["uniqueItems"], bool):
        raise SchemaDefinitionError(
            f"{schema_path}/uniqueItems: must be a boolean"
        )

    if "pattern" in schema:
        pattern = schema["pattern"]
        if not isinstance(pattern, str):
            raise SchemaDefinitionError(f"{schema_path}/pattern: must be a string")
        _compile_pattern(pattern, f"{schema_path}/pattern")

    if "format" in schema:
        fmt = schema["format"]
        if fmt != "date-time":
            raise SchemaDefinitionError(
                f"{schema_path}/format: unsupported format {fmt!r}"
            )

    for keyword in ("minimum", "maximum"):
        if keyword in schema:
            value = schema[keyword]
            if not _is_number(value):
                raise SchemaDefinitionError(
                    f"{schema_path}/{keyword}: must be a finite number"
                )
    if "minimum" in schema and "maximum" in schema:
        if schema["minimum"] > schema["maximum"]:
            raise SchemaDefinitionError(
                f"{schema_path}: minimum cannot exceed maximum"
            )

    for keyword in ("oneOf", "anyOf", "allOf"):
        if keyword in schema:
            branches = schema[keyword]
            if not isinstance(branches, list) or not branches:
                raise SchemaDefinitionError(
                    f"{schema_path}/{keyword}: must be a non-empty list of schemas"
                )
            for index, subschema in enumerate(branches):
                _check_schema(
                    subschema,
                    root,
                    schema_path=_schema_path(schema_path, f"{keyword}/{index}"),
                    ref_stack=ref_stack,
                )

    if "not" in schema:
        _check_schema(
            schema["not"],
            root,
            schema_path=_schema_path(schema_path, "not"),
            ref_stack=ref_stack,
        )


def _matches_type(value: Any, schema_type: str) -> bool:
    if schema_type == "object":
        return isinstance(value, dict)
    if schema_type == "array":
        return isinstance(value, list)
    if schema_type == "string":
        return isinstance(value, str)
    if schema_type == "boolean":
        return isinstance(value, bool)
    if schema_type == "null":
        return value is None
    if schema_type == "number":
        return _is_number(value)
    if schema_type == "integer":
        return _is_integer(value)
    raise SchemaDefinitionError(f"unsupported type: {schema_type}")


def _type_name(value: Any) -> str:
    if value is None:
        return "null"
    if isinstance(value, bool):
        return "boolean"
    if isinstance(value, str):
        return "string"
    if isinstance(value, list):
        return "array"
    if isinstance(value, dict):
        return "object"
    if isinstance(value, int):
        return "integer"
    if isinstance(value, float):
        return "integer" if value.is_integer() else "number"
    return type(value).__name__


def _validate_value(
    instance: Any,
    schema: Any,
    root: Any,
    path: str,
    ref_stack: tuple[str, ...],
) -> None:
    if schema is True:
        return
    if schema is False:
        raise SchemaValidationError(path, "value is not allowed by false schema")
    if not isinstance(schema, dict):
        raise SchemaDefinitionError(f"{path}: invalid schema node")

    if "$ref" in schema:
        ref = schema["$ref"]
        if ref in ref_stack:
            raise SchemaDefinitionError(f"cyclic $ref encountered: {ref!r}")
        target = resolve_local_ref(root, ref)
        _validate_value(instance, target, root, path, ref_stack + (ref,))

    if "type" in schema:
        schema_type = schema["type"]
        types = [schema_type] if isinstance(schema_type, str) else schema_type
        if not any(_matches_type(instance, item) for item in types):
            expected = " or ".join(types)
            raise SchemaValidationError(
                path, f"expected {expected}, got {_type_name(instance)}"
            )

    if "const" in schema and not _json_equal(instance, schema["const"]):
        raise SchemaValidationError(path, f"must equal {schema['const']!r}")

    if "enum" in schema and not any(
        _json_equal(instance, item) for item in schema["enum"]
    ):
        raise SchemaValidationError(path, f"must be one of {schema['enum']!r}")

    if _is_number(instance):
        if "minimum" in schema and instance < schema["minimum"]:
            raise SchemaValidationError(
                path, f"must be >= {schema['minimum']!r}, got {instance!r}"
            )
        if "maximum" in schema and instance > schema["maximum"]:
            raise SchemaValidationError(
                path, f"must be <= {schema['maximum']!r}, got {instance!r}"
            )

    if isinstance(instance, str):
        if "minLength" in schema and len(instance) < schema["minLength"]:
            raise SchemaValidationError(
                path,
                f"string length must be >= {schema['minLength']}, got {len(instance)}",
            )
        if "maxLength" in schema and len(instance) > schema["maxLength"]:
            raise SchemaValidationError(
                path,
                f"string length must be <= {schema['maxLength']}, got {len(instance)}",
            )
        if "pattern" in schema:
            compiled = _compile_pattern(schema["pattern"], path)
            if compiled.search(instance) is None:
                raise SchemaValidationError(
                    path, f"string does not match pattern {schema['pattern']!r}"
                )
        if "format" in schema and schema["format"] == "date-time":
            if not _is_datetime(instance):
                raise SchemaValidationError(
                    path, f"string is not a valid date-time: {instance!r}"
                )

    if isinstance(instance, list):
        if "minItems" in schema and len(instance) < schema["minItems"]:
            raise SchemaValidationError(
                path,
                f"array length must be >= {schema['minItems']}, got {len(instance)}",
            )
        if "maxItems" in schema and len(instance) > schema["maxItems"]:
            raise SchemaValidationError(
                path,
                f"array length must be <= {schema['maxItems']}, got {len(instance)}",
            )
        if schema.get("uniqueItems") is True:
            for index, item in enumerate(instance):
                for previous in instance[:index]:
                    if _json_equal(item, previous):
                        raise SchemaValidationError(
                            path, f"array items must be unique (index {index})"
                        )
        if "items" in schema:
            for index, item in enumerate(instance):
                _validate_value(
                    item,
                    schema["items"],
                    root,
                    f"{path}[{index}]",
                    ref_stack,
                )

    if isinstance(instance, dict):
        required = schema.get("required", [])
        for key in required:
            if key not in instance:
                raise SchemaValidationError(
                    _path_for_property(path, key),
                    "required property is missing",
                )
        properties = schema.get("properties", {})
        for key, subschema in properties.items():
            if key in instance:
                _validate_value(
                    instance[key],
                    subschema,
                    root,
                    _path_for_property(path, key),
                    ref_stack,
                )
        if "additionalProperties" in schema:
            additional = schema["additionalProperties"]
            extras = [key for key in instance if key not in properties]
            if additional is False:
                if extras:
                    raise SchemaValidationError(
                        _path_for_property(path, extras[0]),
                        "additional property is not allowed",
                    )
            elif isinstance(additional, dict):
                for key in extras:
                    _validate_value(
                        instance[key],
                        additional,
                        root,
                        _path_for_property(path, key),
                        ref_stack,
                    )

    if "allOf" in schema:
        for branch in schema["allOf"]:
            _validate_value(instance, branch, root, path, ref_stack)

    if "anyOf" in schema:
        matched = False
        for branch in schema["anyOf"]:
            try:
                _validate_value(instance, branch, root, path, ref_stack)
            except SchemaValidationError:
                continue
            matched = True
            break
        if not matched:
            raise SchemaValidationError(path, "value does not match anyOf branch")

    if "oneOf" in schema:
        matches = 0
        for branch in schema["oneOf"]:
            try:
                _validate_value(instance, branch, root, path, ref_stack)
            except SchemaValidationError:
                continue
            matches += 1
        if matches != 1:
            raise SchemaValidationError(
                path, f"value must match exactly one oneOf branch, matched {matches}"
            )

    if "not" in schema:
        try:
            _validate_value(instance, schema["not"], root, path, ref_stack)
        except SchemaValidationError:
            pass
        else:
            raise SchemaValidationError(path, "value must not match 'not' schema")


def validate(instance: Any, schema: Any, *, path: str = "$") -> None:
    """Validate an instance against a schema, raising on any failure."""
    _check_schema(schema, schema, schema_path="#", ref_stack=())
    _validate_value(instance, schema, schema, path, ())


def load_schema(path: str | Path) -> Any:
    """Load a schema file using strict JSON parsing."""
    return strict_json.load_path(path)
