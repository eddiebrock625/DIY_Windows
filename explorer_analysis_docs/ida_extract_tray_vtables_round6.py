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


OUTPUT_PATH = r"D:\DIY_windows\explorer_analysis_docs\ida_tray_vtables_round6_19041_4522.json"
TRAY_SINGLETON = 0x140434820
TRAY_SINGLETON_SIZE = 0x400


MANUAL_TARGETS = {
    0x140087628: "tray_thread_start",
    0x14002C5BC: "TrayInit",
    0x14007A880: "tray_worker",
    0x14007A8F0: "tray_worker_main_loop",
    0x14007B2B0: "tray_worker_service_setup",
    0x14002D5F8: "tray_init_continuation",
    0x14002E1F8: "Shell_TrayWnd_creation",
    0x14002E368: "Shell_TrayWnd_class_registration",
    0x14007DD80: "common_shell_WndProc",
    0x1400A20DC: "tray_singleton_reference_candidate_A",
    0x14023D320: "tray_singleton_reference_candidate_B",
}


EXPLICIT_VTABLES = {
    0x14036E230: "task_window_record_primary_vtable",
    0x14036CB78: "task_window_record_interface_1",
    0x14036CB58: "task_window_record_interface_2",
    0x14036CB38: "task_window_record_interface_3",
    0x14036CB18: "task_window_record_interface_4",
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
    }


def function_info(ea):
    func = ida_funcs.get_func(ea)
    if not func:
        return {
            "address": hx(ea),
            "function_start": None,
            "name": ida_name.get_name(ea) or None,
            "segment": segment_info(ea),
        }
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


def disassembly(ea, limit=5000):
    func = ida_funcs.get_func(ea)
    if not func:
        return []
    rows = []
    for index, item in enumerate(idautils.FuncItems(func.start_ea)):
        if index >= limit:
            rows.append({"truncated": True, "limit": limit})
            break
        rows.append({
            "address": hx(item),
            "text": idc.generate_disasm_line(item, 0) or "",
        })
    return rows


def xrefs_to(ea):
    rows = []
    for xref in idautils.XrefsTo(ea, 0):
        owner = ida_funcs.get_func(xref.frm)
        rows.append({
            "target": hx(ea),
            "from": hx(xref.frm),
            "type": int(xref.type),
            "is_code": bool(xref.iscode),
            "instruction": idc.generate_disasm_line(xref.frm, 0) or "",
            "owner": function_info(owner.start_ea if owner else xref.frm),
            "from_segment": segment_info(xref.frm),
        })
    return rows


def address_refs_from(ea):
    func = ida_funcs.get_func(ea)
    if not func:
        return []
    rows = []
    seen = set()
    for item in idautils.FuncItems(func.start_ea):
        for target in list(idautils.CodeRefsFrom(item, 0)) + list(idautils.DataRefsFrom(item)):
            key = (item, target)
            if key in seen:
                continue
            seen.add(key)
            rows.append({
                "site": hx(item),
                "instruction": idc.generate_disasm_line(item, 0) or "",
                "target": hx(target),
                "target_name": ida_name.get_name(target) or None,
                "target_segment": segment_info(target),
                "target_function": function_info(target),
            })
    return rows


def collect_function(ea, role, object_refs=None):
    func = ida_funcs.get_func(ea)
    start = func.start_ea if func else ea
    pseudocode, error = decompile(start)
    return {
        "role": role,
        "function": function_info(start),
        "object_references": object_refs or [],
        "xrefs_to": xrefs_to(start),
        "address_references": address_refs_from(start),
        "pseudocode": pseudocode,
        "decompile_error": error,
        "disassembly": disassembly(start),
    }


def collect_tray_region_xrefs():
    rows = []
    seen = set()
    for offset in range(TRAY_SINGLETON_SIZE):
        target = TRAY_SINGLETON + offset
        for row in xrefs_to(target):
            key = (row["target"], row["from"], row["type"])
            if key in seen:
                continue
            seen.add(key)
            row["target_offset"] = "0x%X" % offset
            rows.append(row)
    return rows


def looks_like_vtable(ea, slots=24):
    seg = ida_segment.getseg(ea)
    if not seg or (seg.perm & 4):
        return False
    function_count = 0
    for index in range(slots):
        value = ida_bytes.get_qword(ea + index * 8)
        func = ida_funcs.get_func(value)
        if func and func.start_ea == value:
            function_count += 1
    return function_count >= 2


def vtable_record(ea, role, slots=40):
    entries = []
    for index in range(slots):
        slot = ea + index * 8
        value = ida_bytes.get_qword(slot)
        func = ida_funcs.get_func(value)
        entries.append({
            "index": index,
            "byte_offset": "0x%X" % (index * 8),
            "slot": hx(slot),
            "value": hx(value),
            "value_name": ida_name.get_name(value) or None,
            "function": function_info(value) if func and func.start_ea == value else None,
        })
    return {
        "address": hx(ea),
        "name": ida_name.get_name(ea) or None,
        "role": role,
        "segment": segment_info(ea),
        "xrefs_to": xrefs_to(ea),
        "entries": entries,
    }


def main():
    ida_auto.auto_wait()
    region_xrefs = collect_tray_region_xrefs()

    owners = {}
    owner_refs = {}
    for row in region_xrefs:
        start_text = row["owner"].get("function_start")
        if not start_text:
            continue
        start = int(start_text, 16)
        owners[start] = "references_tray_singleton"
        owner_refs.setdefault(start, []).append(row)

    targets = dict(MANUAL_TARGETS)
    for start, role in owners.items():
        targets.setdefault(start, role)

    functions = []
    seen = set()
    for requested, role in targets.items():
        func = ida_funcs.get_func(requested)
        start = func.start_ea if func else requested
        if start in seen:
            continue
        seen.add(start)
        functions.append(collect_function(start, role, owner_refs.get(start)))

    candidates = dict(EXPLICIT_VTABLES)
    for record in functions:
        for ref in record["address_references"]:
            target = int(ref["target"], 16)
            if looks_like_vtable(target):
                candidates.setdefault(target, "referenced_by_%s" % record["function"]["function_start"])

    vtables = [vtable_record(ea, role) for ea, role in sorted(candidates.items())]
    evidence = {
        "schema": 6,
        "input_file": ida_nalt.get_input_file_path(),
        "image_base": hx(ida_nalt.get_imagebase()),
        "tray_singleton": hx(TRAY_SINGLETON),
        "tray_singleton_size_scanned": TRAY_SINGLETON_SIZE,
        "tray_region_xref_count": len(region_xrefs),
        "unique_owner_function_count": len(owners),
        "function_count": len(functions),
        "decompiled_function_count": sum(1 for row in functions if row["pseudocode"]),
        "vtable_candidate_count": len(vtables),
        "tray_region_xrefs": region_xrefs,
        "functions": functions,
        "vtables": vtables,
    }
    os.makedirs(os.path.dirname(OUTPUT_PATH), exist_ok=True)
    with open(OUTPUT_PATH, "w", encoding="utf-8") as stream:
        json.dump(evidence, stream, ensure_ascii=False, indent=2)
    print("Explorer tray/vtable round 6 evidence written to %s" % OUTPUT_PATH)
    print("Scanned %d tray-object xrefs from %d owner functions" % (
        evidence["tray_region_xref_count"], evidence["unique_owner_function_count"]))
    print("Decompiled %d/%d functions and found %d vtable candidates" % (
        evidence["decompiled_function_count"], evidence["function_count"],
        evidence["vtable_candidate_count"]))


try:
    with ida_kernwin.disabled_script_timeout_t():
        main()
except Exception:
    with open(OUTPUT_PATH + ".error.txt", "w", encoding="utf-8") as stream:
        stream.write(traceback.format_exc())
    raise
