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


OUTPUT_PATH = r"D:\DIY_windows\explorer_analysis_docs\ida_tray_constructor_round7_19041_4522.json"

SEEDS = {
    0x140015BCC: "tray_singleton_layout_initializer",
    0x1400A20DC: "tray_singleton_initializer_wrapper",
    0x14003C5A0: "tray_service_query",
    0x140253384: "tray_result_callback_dispatch",
    0x14023D320: "tray_result_callback_wrapper",
    0x14000FADC: "tray_state_query",
    0x14003CA94: "tray_cross_thread_dispatch",
    0x14007DD80: "common_shell_WndProc",
    0x14002E368: "Shell_TrayWnd_class_registration",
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
                "target_segment": segment_info(target),
                "target_function": function_info(target),
                "is_direct_call": mnemonic == "call" and target in code,
            })
    return rows


def disassembly(ea, limit=6000):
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


def collect_function(ea, role):
    func = ida_funcs.get_func(ea)
    start = func.start_ea if func else ea
    pseudocode, error = decompile(start)
    return {
        "role": role,
        "function": function_info(start),
        "xrefs_to": xrefs_to(start),
        "references": references_from(start),
        "pseudocode": pseudocode,
        "decompile_error": error,
        "disassembly": disassembly(start),
    }


def looks_like_vtable(ea):
    seg = ida_segment.getseg(ea)
    if not seg or (seg.perm & getattr(ida_segment, "SEGPERM_EXEC", 1)):
        return False
    function_count = 0
    for index in range(8):
        value = ida_bytes.get_qword(ea + index * 8)
        func = ida_funcs.get_func(value)
        if func and func.start_ea == value:
            function_count += 1
    return function_count >= 2


def vtable_record(ea, role, slots=20):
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

    # Follow one direct-call layer from the layout initializer. This captures
    # base/embedded-object constructors without exploding into the whole app.
    targets = dict(SEEDS)
    seed_refs = references_from(0x140015BCC)
    for ref in seed_refs:
        if ref["is_direct_call"] and ref["target_function"].get("function_start"):
            ea = int(ref["target_function"]["function_start"], 16)
            targets.setdefault(ea, "direct_callee_of_tray_layout_initializer")

    functions = []
    seen = set()
    for ea, role in targets.items():
        func = ida_funcs.get_func(ea)
        start = func.start_ea if func else ea
        if start in seen:
            continue
        seen.add(start)
        functions.append(collect_function(start, role))

    candidates = {}
    for record in functions:
        for ref in record["references"]:
            target = int(ref["target"], 16)
            if looks_like_vtable(target):
                candidates.setdefault(target, "referenced_by_%s" % record["function"]["function_start"])

    vtables = [vtable_record(ea, role) for ea, role in sorted(candidates.items())]

    # Decompile the first eight methods of every newly identified table. This
    # includes slot +0x10 used by the common Shell WndProc dispatcher.
    method_targets = {}
    for table in vtables:
        for entry in table["entries"][:8]:
            function = entry.get("function")
            if function and function.get("function_start"):
                ea = int(function["function_start"], 16)
                method_targets.setdefault(
                    ea, "vtable_%s_slot_%d" % (table["address"], entry["index"]))

    methods = []
    for ea, role in method_targets.items():
        if ea not in seen:
            seen.add(ea)
            methods.append(collect_function(ea, role))

    evidence = {
        "schema": 7,
        "input_file": ida_nalt.get_input_file_path(),
        "image_base": hx(ida_nalt.get_imagebase()),
        "seed_count": len(SEEDS),
        "function_count": len(functions),
        "decompiled_function_count": sum(1 for row in functions if row["pseudocode"]),
        "vtable_candidate_count": len(vtables),
        "vtable_method_count": len(methods),
        "decompiled_vtable_method_count": sum(1 for row in methods if row["pseudocode"]),
        "functions": functions,
        "vtables": vtables,
        "vtable_methods": methods,
    }
    os.makedirs(os.path.dirname(OUTPUT_PATH), exist_ok=True)
    with open(OUTPUT_PATH, "w", encoding="utf-8") as stream:
        json.dump(evidence, stream, ensure_ascii=False, indent=2)
    print("Explorer tray constructor round 7 evidence written to %s" % OUTPUT_PATH)
    print("Decompiled %d/%d constructor-related functions" % (
        evidence["decompiled_function_count"], evidence["function_count"]))
    print("Found %d vtable candidates and decompiled %d/%d selected methods" % (
        evidence["vtable_candidate_count"], evidence["decompiled_vtable_method_count"],
        evidence["vtable_method_count"]))


try:
    with ida_kernwin.disabled_script_timeout_t():
        main()
except Exception:
    with open(OUTPUT_PATH + ".error.txt", "w", encoding="utf-8") as stream:
        stream.write(traceback.format_exc())
    raise
