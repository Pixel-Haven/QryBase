#!/usr/bin/env python3
"""Clean-room structural and contract validator for core/openapi/v2.openapi.json."""

import json
import re
import sys
from pathlib import Path

EXPECTED_FEATURES = {
    "compare_sync",
    "data_rewind",
    "query_insights",
    "result_charts",
    "encrypted_export",
    "env_var_references",
    "linked_folders",
    "team_catalog",
    "icloud_sync",
    "service_sync",
    "team_library",
    "shared_links",
}

REQUIRED_PATHS = {
    "/healthz",
    "/readyz",
    "/.well-known/oauth-protected-resource",
    "/.well-known/openid-configuration",
    "/oauth/authorize",
    "/oauth/token",
    "/oauth/revoke",
    "/v2/me",
    "/v2/pricing",
    "/v2/devices",
    "/v2/devices/{device_id}",
    "/v2/devices/{device_id}/entitlement",
    "/v2/entitlement-keys",
    "/v2/sync/scopes",
    "/v2/sync/scopes/{scope}/changes",
    "/v2/sync/scopes/{team_id}/stopped",
    "/v2/sync/key-device",
    "/v2/teams",
    "/v2/teams/{team_id}",
    "/v2/teams/{team_id}/seats",
    "/v2/teams/{team_id}/members/{member_id}",
    "/v2/teams/{team_id}/invitations",
    "/v2/teams/{team_id}/invitations/{invitation_id}",
    "/v2/teams/{team_id}/invitations/{invitation_id}/resend",
    "/v2/share-limits",
    "/v2/shares",
    "/v2/shares/{share_id}",
    "/v2/shared/{token}",
    "/v2/shared/{token}/report",
}


def resolve_ref(doc: dict, ref: str) -> bool:
    if not ref.startswith("#/"):
        return False
    cur = doc
    for part in ref[2:].split("/"):
        part = part.replace("~1", "/").replace("~0", "~")
        if not isinstance(cur, dict) or part not in cur:
            return False
        cur = cur[part]
    return True


def walk_refs(node, refs: list[str]) -> None:
    if isinstance(node, dict):
        if "$ref" in node and isinstance(node["$ref"], str):
            refs.append(node["$ref"])
        for v in node.values():
            walk_refs(v, refs)
    elif isinstance(node, list):
        for item in node:
            walk_refs(item, refs)


def main() -> int:
    spec_path = Path(sys.argv[1]) if len(sys.argv) > 1 else Path("core/openapi/v2.openapi.json")
    doc = json.loads(spec_path.read_text(encoding="utf-8"))
    errors: list[str] = []

    if doc.get("openapi") != "3.0.3":
        errors.append(f"expected openapi 3.0.3, got {doc.get('openapi')!r}")

    # Verify all $ref targets resolve cleanly
    refs: list[str] = []
    walk_refs(doc, refs)
    for ref in refs:
        if not resolve_ref(doc, ref):
            errors.append(f"dangling $ref: {ref}")

    # Verify required paths exist
    paths = doc.get("paths", {})
    missing_paths = sorted(REQUIRED_PATHS - set(paths.keys()))
    if missing_paths:
        errors.append(f"missing required paths: {missing_paths}")

    # Verify unique operationIds and path parameter alignment
    seen_op_ids: set[str] = set()
    http_methods = {"get", "post", "put", "patch", "delete", "head", "options"}
    for path_key, path_item in paths.items():
        path_vars = set(re.findall(r"\{([^}]+)\}", path_key))
        shared_params = {
            (doc["components"]["parameters"][p["$ref"].split("/")[-1]]["name"]
             if "$ref" in p else p["name"])
            for p in path_item.get("parameters", [])
            if (doc["components"]["parameters"][p["$ref"].split("/")[-1]]["in"]
                if "$ref" in p else p["in"]) == "path"
        }
        for method, op in path_item.items():
            if method not in http_methods:
                continue
            op_id = op.get("operationId")
            if not op_id:
                errors.append(f"{method.upper()} {path_key}: missing operationId")
            elif op_id in seen_op_ids:
                errors.append(f"duplicate operationId: {op_id}")
            else:
                seen_op_ids.add(op_id)
            op_params = {
                (doc["components"]["parameters"][p["$ref"].split("/")[-1]]["name"]
                 if "$ref" in p else p["name"])
                for p in op.get("parameters", [])
                if (doc["components"]["parameters"][p["$ref"].split("/")[-1]]["in"]
                    if "$ref" in p else p["in"]) == "path"
            }
            declared = shared_params | op_params
            if declared != path_vars:
                errors.append(
                    f"{method.upper()} {path_key}: path params mismatch (template={sorted(path_vars)}, declared={sorted(declared)})"
                )

    # Verify all 12 FeatureCode enum entries match PRD.md
    feature_enum = set(doc["components"]["schemas"]["FeatureCode"]["enum"])
    if feature_enum != EXPECTED_FEATURES:
        errors.append(
            f"FeatureCode enum mismatch: missing={sorted(EXPECTED_FEATURES - feature_enum)}, extra={sorted(feature_enum - EXPECTED_FEATURES)}"
        )

    # Verify RFC 9457 ProblemDetails required fields
    pd_req = set(doc["components"]["schemas"]["ProblemDetails"]["required"])
    for field in ("type", "title", "status", "detail", "code"):
        if field not in pd_req:
            errors.append(f"ProblemDetails missing required RFC 9457 field: {field}")

    if errors:
        for err in errors:
            print(f"ERROR: {err}", file=sys.stderr)
        return 1

    print(
        f"OK: {spec_path} validated ({len(paths)} paths, {len(seen_op_ids)} operations, {len(refs)} $refs, 12 feature codes)."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
