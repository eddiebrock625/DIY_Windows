import json
import os
import traceback

import ida_auto
import ida_bytes
import ida_funcs
import ida_kernwin
import ida_name
import ida_nalt
import ida_segment
import idautils
import idc


OUTPUT_PATH = r"D:\DIY_windows\explorer_analysis_docs\ida_tray_interface_methods_round8_19041_4522.json"


# Exact vptr writes recovered from sub_140015BCC in round 7. Slot counts are
# bounded by the next table address where possible; the last primary table is
# conservatively scanned until non-function data.
TABLES = {
    0x140373FA8: (7, "tray_plus_A8_SHCreateDesktop_interface"),
    0x140373FE0: (38, "tray_plus_38_large_service_interface"),
    0x140374110: (4, "tray_plus_30_interface"),
    0x140374130: (4, "tray_plus_40_interface"),
    0x140374150: (6, "tray_plus_18_message_filter_interface"),
    0x140374180: (7, "tray_plus_10_interface"),
    0x1403741B8: (4, "tray_plus_28_interface"),
    0x1403741D8: (5, "tray_plus_20_interface"),
    0x140374200: (12, "tray_primary_window_dispatch_interface"),
}


def hx(value):
    return None if value is None else "0x%X" % int(value)


def segment_info(ea):
    seg = ida_segment.getseg(ea)
    if not seg:
        return None
    return {
        "name": ida_segment.get_segm_name(seg),
        "start": hx(seg.start_ea),
        "end": hx(seg.end_ea),
        "permissions": int(seg.perm),
        "executable": bool(seg.perm & getattr(ida_segment, "SEGPERM_EXEC", 1)),
    }


def function_info(ea):
    func = ida_funcs.get_func(ea)
    if not func:
        return {"address": hx(ea), "function_start": None,
                "name": ida_name.get_name(ea) or None, "segment": segment_info(ea)}
    return {
        "address": hx(ea),
        "function_start": hx(func.start_ea),
        "function_end": hx(func.end_ea),
        "size": func.end_ea - func.start_ea,
        "name": ida_name.get_name(func.start_ea) or None,
        "segment": segment_info(func.start_ea),
    }


def decompile(ea):
    try:
        import ida_hexrays
        cfunc = ida_hexrays.decompile(ea)
        if cfunc is None:
            return None, "Hex-Rays returned no cfunc"
        return str(cfunc), None
    except Exception as exc:
        return None, "%s: %s" % (type(exc).__name__, exc)


def references_from(ea):
    func = ida_funcs.get_func(ea)
    if not func:
        return []
    rows = []
    seen = set()
    for item in idautils.FuncItems(func.start_ea):
        mnemonic = idc.print_insn_mnem(item).lower()
        code = list(idautils.CodeRefsFrom(item, 0))
        data = list(idautils.DataRefsFrom(item))
        for target in code + data:
            key = (item, target)
            if key in seen:
                continue
            seen.add(key)
            rows.append({
                "site": hx(item),
                "mnemonic": mnemonic,
                "instruction": idc.generate_disasm_line(item, 0) or "",
                "target": hx(target),
                "target_name": ida_name.get_name(target) or None,
                "target_function": function_info(target),
                "target_segment": segment_info(target),
            })
    return rows


def xrefs_to(ea):
    rows = []
    for xref in idautils.XrefsTo(ea, 0):
        owner = ida_funcs.get_func(xref.frm)
        rows.append({
            "from": hx(xref.frm),
            "type": int(xref.type),
            "is_code": bool(xref.iscode),
            "instruction": idc.generate_disasm_line(xref.frm, 0) or "",
            "owner": function_info(owner.start_ea if owner else xref.frm),
            "segment": segment_info(xref.frm),
        })
    return rows


def disassembly(ea, limit=8000):
    func = ida_funcs.get_func(ea)
    if not func:
        return []
    rows = []
    for index, item in enumerate(idautils.FuncItems(func.start_ea)):
        if index >= limit:
            rows.append({"truncated": True, "limit": limit})
            break
        rows.append({"address": hx(item), "text": idc.generate_disasm_line(item, 0) or ""})
    return rows


def collect_function(ea, roles):
    func = ida_funcs.get_func(ea)
    start = func.start_ea if func else ea
    pseudocode, error = decompile(start)
    return {
        "roles": roles,
        "function": function_info(start),
        "xrefs_to": xrefs_to(start),
        "references": references_from(start),
        "pseudocode": pseudocode,
        "decompile_error": error,
        "disassembly": disassembly(start),
    }


def table_record(ea, declared_slots, role):
    entries = []
    non_function_run = 0
    for index in range(declared_slots):
        slot = ea + index * 8
        value = ida_bytes.get_qword(slot)
        func = ida_funcs.get_func(value)
        exact = bool(func and func.start_ea == value)
        if exact:
            non_function_run = 0
        else:
            non_function_run += 1
        entries.append({
            "index": index,
            "byte_offset": "0x%X" % (index * 8),
            "slot": hx(slot),
            "value": hx(value),
            "value_name": ida_name.get_name(value) or None,
            "function": function_info(value) if exact else None,
            "slot_xrefs": xrefs_to(slot),
        })
        # Only the final primary table uses a conservative oversized bound.
        if role == "tray_primary_window_dispatch_interface" and index >= 2 and non_function_run >= 2:
            break
    return {
        "address": hx(ea),
        "name": ida_name.get_name(ea) or None,
        "role": role,
        "declared_slot_bound": declared_slots,
        "segment": segment_info(ea),
        "xrefs_to": xrefs_to(ea),
        "entries": entries,
    }


def direct_tail_targets(record):
    info = record["function"]
    size = info.get("size") or 0
    if size > 32:
        return []
    targets = []
    for ref in record["references"]:
        if ref["mnemonic"] in ("jmp", "call") and ref["target_function"].get("function_start"):
            targets.append(int(ref["target_function"]["function_start"], 16))
    return targets


def main():
    ida_auto.auto_wait()
    tables = [table_record(ea, slots, role)
              for ea, (slots, role) in sorted(TABLES.items())]

    method_roles = {}
    for table in tables:
        for entry in table["entries"]:
            function = entry.get("function")
            if not function or not function.get("function_start"):
                continue
            ea = int(function["function_start"], 16)
            method_roles.setdefault(ea, []).append({
                "table": table["address"],
                "table_role": table["role"],
                "slot": entry["index"],
                "byte_offset": entry["byte_offset"],
            })

    methods = []
    by_ea = {}
    for ea, roles in method_roles.items():
        record = collect_function(ea, roles)
        methods.append(record)
        by_ea[ea] = record

    # Small MSVC adjustor thunks frequently occupy interface tables. Follow
    # their direct jump/call target so the underlying implementation is also
    # available without another extraction round.
    implementations = {}
    for ea, record in by_ea.items():
        for target in direct_tail_targets(record):
            if target not in by_ea:
                implementations.setdefault(target, []).append({
                    "reached_from": hx(ea),
                    "source_roles": record["roles"],
                })
    implementation_records = [collect_function(ea, roles)
                              for ea, roles in implementations.items()]

    evidence = {
        "schema": 8,
        "input_file": ida_nalt.get_input_file_path(),
        "image_base": hx(ida_nalt.get_imagebase()),
        "table_count": len(tables),
        "unique_method_count": len(methods),
        "decompiled_method_count": sum(1 for row in methods if row["pseudocode"]),
        "followed_implementation_count": len(implementation_records),
        "decompiled_implementation_count": sum(1 for row in implementation_records if row["pseudocode"]),
        "tables": tables,
        "methods": methods,
        "implementations": implementation_records,
    }
    os.makedirs(os.path.dirname(OUTPUT_PATH), exist_ok=True)
    with open(OUTPUT_PATH, "w", encoding="utf-8") as stream:
        json.dump(evidence, stream, ensure_ascii=False, indent=2)
    print("Explorer tray interface round 8 evidence written to %s" % OUTPUT_PATH)
    print("Decoded %d tables with %d unique methods (%d decompiled)" % (
        evidence["table_count"], evidence["unique_method_count"],
        evidence["decompiled_method_count"]))
    print("Followed and decompiled %d/%d adjustor-thunk implementations" % (
        evidence["decompiled_implementation_count"],
        evidence["followed_implementation_count"]))


try:
    with ida_kernwin.disabled_script_timeout_t():
        main()
except Exception:
    with open(OUTPUT_PATH + ".error.txt", "w", encoding="utf-8") as stream:
        stream.write(traceback.format_exc())
    raise
