#!/usr/bin/env python3
"""Convert a Flowdeck v1 JSON bundle into ovs-ofctl add-group/add-meter/add-flow lines.

Groups, then meters, then flows (same order Flowdeck Sync uses). Port names stay
as names (in_port=eth2, output:eth3). OpenFlow 1.3 is required for groups/meters.
"""
from __future__ import annotations

import argparse
import json
import sys


def action_text(action: dict) -> str:
    kind = action.get("type") or "raw"
    value = action.get("value")
    if kind == "raw":
        return value or ""
    if kind == "normal":
        return "NORMAL"
    if value is None or value == "":
        return kind
    if kind == "goto_table":
        return f"goto_table:{value}"
    return f"{kind}:{value}"


def match_text(match: dict) -> str:
    parts = []
    for key, val in match.items():
        parts.append(f"{key}={val}")
    return ",".join(parts)


def bucket_text(bucket: dict) -> str:
    parts = []
    for key in ("weight", "watch_port", "watch_group"):
        if key in bucket and bucket[key] is not None:
            parts.append(f"{key}:{bucket[key]}")
    actions = ",".join(action_text(a) for a in bucket.get("actions") or [])
    parts.append(f"actions={actions}")
    return "bucket=" + ",".join(parts)


def group_line(bridge: str, group: dict) -> str:
    fields = [
        f"group_id={group['group_id']}",
        f"type={group['type']}",
    ]
    if group.get("selection_method"):
        fields.append(f"selection_method={group['selection_method']}")
    if group.get("fields"):
        raw = group["fields"]
        if isinstance(raw, (list, tuple)):
            raw = ",".join(raw)
        fields.append(f"fields({raw})")
    fields.extend(bucket_text(b) for b in group.get("buckets") or [])
    body = ",".join(fields)
    return f"ovs-ofctl -O OpenFlow13 add-group {bridge} {body}"


def meter_line(bridge: str, meter: dict) -> str:
    fields = [f"meter={meter['meter_id']}"]
    fields.extend(meter.get("flags") or [])
    for band in meter.get("bands") or []:
        kind = band.get("type") or "drop"
        rate = band.get("rate")
        text = f"band=type={kind},rate={rate}"
        if band.get("burst_size") is not None:
            text += f",burst_size={band['burst_size']}"
        if band.get("prec_level") is not None:
            text += f",prec_level={band['prec_level']}"
        fields.append(text)
    body = ",".join(fields)
    return f"ovs-ofctl -O OpenFlow13 add-meter {bridge} {body}"


def flow_line(bridge: str, flow: dict) -> str:
    parts = [
        f"table={flow.get('table', 0)}",
        f"priority={flow.get('priority', 0)}",
    ]
    match = match_text(flow.get("match") or {})
    if match:
        parts.append(match)
    actions = ",".join(action_text(a) for a in flow.get("actions") or [])
    spec = ",".join(parts) + f",actions={actions}"
    return f"ovs-ofctl -O OpenFlow13 add-flow {bridge} {spec}"


def bundle_to_commands(doc: dict, bridge: str = "main-net") -> list[str]:
    if doc.get("format") not in (None, "flowdeck/v1"):
        raise ValueError(f"unsupported format: {doc.get('format')}")
    cmds = []
    for g in doc.get("groups") or []:
        cmds.append(group_line(bridge, g))
    for m in doc.get("meters") or []:
        cmds.append(meter_line(bridge, m))
    for f in doc.get("flows") or []:
        cmds.append(flow_line(bridge, f))
    return cmds


OFCTL_PREFIX = "ovs-ofctl -O OpenFlow13 "


def apply_commands(container: str, cmds: list[str]) -> None:
    """Run each ovs-ofctl line in the container without a shell (parentheses stay)."""
    import subprocess

    for line in cmds:
        if not line.startswith(OFCTL_PREFIX):
            raise ValueError(f"cannot parse: {line}")
        verb, rest = line[len(OFCTL_PREFIX) :].split(" ", 1)
        bridge, spec = rest.split(" ", 1)
        full = [
            "docker",
            "exec",
            container,
            "ovs-ofctl",
            "-O",
            "OpenFlow13",
            verb,
            bridge,
            spec,
        ]
        p = subprocess.run(full, capture_output=True, text=True)
        if p.returncode != 0:
            raise RuntimeError(
                f"{' '.join(full)} failed ({p.returncode}): {p.stdout}{p.stderr}"
            )


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("json_path")
    ap.add_argument("--bridge", default="main-net")
    ap.add_argument("--exec", dest="container", default=None)
    args = ap.parse_args()
    with open(args.json_path, encoding="utf-8") as fh:
        doc = json.load(fh)
    cmds = bundle_to_commands(doc, args.bridge)
    for line in cmds:
        print(line)
    if args.container:
        apply_commands(args.container, cmds)


if __name__ == "__main__":
    try:
        main()
    except Exception as exc:
        print(exc, file=sys.stderr)
        raise SystemExit(1)
