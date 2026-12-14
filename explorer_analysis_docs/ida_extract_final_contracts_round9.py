import json
import os
import struct
import traceback
import uuid

import ida_auto
import ida_bytes
import ida_funcs
import ida_kernwin
import ida_name
import ida_nalt
import ida_segment
import idautils
import idc


OUTPUT_PATH = r"D:\DIY_windows\explorer_analysis_docs\ida_final_contracts_round9_19041_4522.json"


TARGETS = {
    0x1400932D0: "Shell_TrayWnd_WM_CREATE",
    0x140251864: "Shell_TrayWnd_WM_DESTROY",
    0x140250F54: "tray_close_and_shutdown_path",
    0x140098160: "tray_WM_COMMAND_dispatch",
    0x1400659F0: "tray_window_relationship_update",
    0x14009A0E4: "tray_power_or_session_change",
    0x14000C674: "tray_session_change_message",
    0x14000B630: "tray_hotkey_dispatch_high_range",
    0x140251D00: "tray_hotkey_dispatch_low_range",
    0x1402553AC: "private_message_0x4E5_pidl_change",
    0x140254428: "private_message_0x4E6",
    0x140065A4C: "private_message_0x4EE",
    0x140254F9C: "private_message_0x4E9",
    0x140255058: "private_message_0x4EA",
    0x140251798: "private_message_0x4F0",
    0x140254D14: "private_message_0x4F2",
}


GUIDS = {
    0x1403A8A18: "tray_service_getter_CLSID",
    0x1403A7FB0: "tray_service_getter_IID",
    0x1403A9F30: "TrayInit_internal_service_CLSID",
    0x1403A6E38: "TrayInit_internal_service_IID",
    0x1403AC710: "TrayInit_power_setting_GUID",
    0x1403ABE60: "desktop_service_factory_IID",
}


QITAB_ADDRESS = 0x1403731E0
QITAB_MAX_ENTRIES = 24


def hx(value):
    return None if value is None else "0x%X" % int(value)


def segment_info(ea):
    seg = ida_segment.getseg(ea)
    if not seg:
        return None
    return {"name": ida_segment.get_segm_name(seg), "start": hx(seg.start_ea),
            "end": hx(seg.end_ea), "permissions": int(seg.perm)}


def function_info(ea):
    func = ida_funcs.get_func(ea)
    if not func:
        return {"address": hx(ea), "function_start": None,
                "name": ida_name.get_name(ea) or None, "segment": segment_info(ea)}
    return {"address": hx(ea), "function_start": hx(func.start_ea),
            "function_end": hx(func.end_ea), "size": func.end_ea - func.start_ea,
            "name": ida_name.get_name(func.start_ea) or None,
            "segment": segment_info(func.start_ea)}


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


def disassembly(ea, limit=10000):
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
    return {"role": role, "function": function_info(start),
            "references": references_from(start), "pseudocode": pseudocode,
            "decompile_error": error, "disassembly": disassembly(start)}


def guid_string(ea):
    raw = ida_bytes.get_bytes(ea, 16)
    if not raw or len(raw) != 16:
        return None, None
    data1, data2, data3 = struct.unpack_from("<IHH", raw, 0)
    canonical = "%08X-%04X-%04X-%02X%02X-%s" % (
        data1, data2, data3, raw[8], raw[9], "".join("%02X" % b for b in raw[10:16]))
    return canonical, raw.hex()


def collect_guids():
    rows = []
    for ea, role in GUIDS.items():
        value, raw = guid_string(ea)
        rows.append({"address": hx(ea), "role": role,
                     "ida_name": ida_name.get_name(ea) or None,
                     "guid": value, "raw_hex": raw, "xrefs": [
                         {"from": hx(x.frm), "type": int(x.type),
                          "instruction": idc.generate_disasm_line(x.frm, 0) or ""}
                         for x in idautils.XrefsTo(ea, 0)]})
    return rows


def collect_qitab():
    rows = []
    for index in range(QITAB_MAX_ENTRIES):
        slot = QITAB_ADDRESS + index * 16
        iid_pointer = ida_bytes.get_qword(slot)
        offset = ida_bytes.get_dword(slot + 8)
        if iid_pointer == 0:
            rows.append({"index": index, "slot": hx(slot), "terminator": True})
            break
        guid, raw = guid_string(iid_pointer)
        rows.append({
            "index": index,
            "slot": hx(slot),
            "iid_pointer": hx(iid_pointer),
            "iid_name": ida_name.get_name(iid_pointer) or None,
            "iid": guid,
            "iid_raw_hex": raw,
            "object_offset": offset,
            "object_offset_hex": "0x%X" % offset,
        })
    return {"address": hx(QITAB_ADDRESS),
            "name": ida_name.get_name(QITAB_ADDRESS) or None,
            "entries": rows}


def main():
    ida_auto.auto_wait()
    functions = [collect_function(ea, role) for ea, role in TARGETS.items()]
    evidence = {
        "schema": 9,
        "input_file": ida_nalt.get_input_file_path(),
        "image_base": hx(ida_nalt.get_imagebase()),
        "target_count": len(functions),
        "decompiled_target_count": sum(1 for row in functions if row["pseudocode"]),
        "guids": collect_guids(),
        "qitab": collect_qitab(),
        "functions": functions,
    }
    os.makedirs(os.path.dirname(OUTPUT_PATH), exist_ok=True)
    with open(OUTPUT_PATH, "w", encoding="utf-8") as stream:
        json.dump(evidence, stream, ensure_ascii=False, indent=2)
    print("Explorer final contracts round 9 evidence written to %s" % OUTPUT_PATH)
    print("Decompiled %d/%d final message helpers" % (
        evidence["decompiled_target_count"], evidence["target_count"]))
    print("Extracted %d fixed GUIDs and %d QITAB entries" % (
        len(evidence["guids"]), len(evidence["qitab"]["entries"])))


try:
    with ida_kernwin.disabled_script_timeout_t():
        main()
except Exception:
    with open(OUTPUT_PATH + ".error.txt", "w", encoding="utf-8") as stream:
        stream.write(traceback.format_exc())
    raise
