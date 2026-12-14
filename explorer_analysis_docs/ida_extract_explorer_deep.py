import json
import os
import traceback

import ida_auto
import ida_bytes
import ida_funcs
import ida_ida
import ida_idaapi
import ida_kernwin
import ida_nalt
import ida_name
import ida_segment
import idautils
import idc


OUTPUT_PATH = r"D:\DIY_windows\explorer_analysis_docs\ida_deep_evidence_19041_4522.json"


def hex_ea(value):
    return None if value is None else f"0x{int(value):X}"


def function_record(ea):
    func = ida_funcs.get_func(ea)
    if not func:
        return {
            "address": hex_ea(ea),
            "function_start": None,
            "name": ida_name.get_name(ea) or None,
        }
    return {
        "address": hex_ea(ea),
        "function_start": hex_ea(func.start_ea),
        "function_end": hex_ea(func.end_ea),
        "size": func.end_ea - func.start_ea,
        "name": ida_name.get_name(func.start_ea) or None,
    }


def disassembly_for_function(ea, instruction_limit=300):
    func = ida_funcs.get_func(ea)
    if not func:
        return []
    rows = []
    for index, item_ea in enumerate(idautils.FuncItems(func.start_ea)):
        if index >= instruction_limit:
            rows.append({"truncated": True, "instruction_limit": instruction_limit})
            break
        rows.append(
            {
                "address": hex_ea(item_ea),
                "text": idc.generate_disasm_line(item_ea, 0) or "",
            }
        )
    return rows


def decompile_function(ea):
    try:
        import ida_hexrays

        cfunc = ida_hexrays.decompile(ea)
        if cfunc is None:
            return None
        return str(cfunc)
    except Exception as exc:
        return f"<decompilation unavailable: {exc}>"


def callers_of(ea):
    callers = []
    seen = set()
    for xref in idautils.XrefsTo(ea, 0):
        record = function_record(xref.frm)
        key = (record.get("function_start"), hex_ea(xref.frm))
        if key in seen:
            continue
        seen.add(key)
        record["xref_from"] = hex_ea(xref.frm)
        record["xref_type"] = int(xref.type)
        callers.append(record)
    return callers


def direct_calls_from(ea):
    func = ida_funcs.get_func(ea)
    if not func:
        return []
    calls = []
    seen = set()
    for item_ea in idautils.FuncItems(func.start_ea):
        if idc.print_insn_mnem(item_ea).lower() != "call":
            continue
        code_refs = list(idautils.CodeRefsFrom(item_ea, 0))
        data_refs = list(idautils.DataRefsFrom(item_ea))
        if not code_refs and not data_refs:
            calls.append(
                {
                    "call_site": hex_ea(item_ea),
                    "target": None,
                    "target_name": None,
                    "indirect": True,
                }
            )
            continue
        for target in code_refs + data_refs:
            key = (item_ea, target)
            if key in seen:
                continue
            seen.add(key)
            calls.append(
                {
                    "call_site": hex_ea(item_ea),
                    "target": hex_ea(target),
                    "target_name": ida_name.get_name(target) or None,
                    "target_function": function_record(target),
                    "indirect": target in data_refs,
                }
            )
    return calls


TARGET_NAMES = (
    "start",
    "WinMain",
    "?__scrt_common_main_seh@@YAHXZ",
)

TARGET_ADDRESSES = (
    0x140023350,  # IDA's WinMain
    0x140087568,  # direct SHCreateDesktop wrapper/caller region
    0x14002CEEE,  # RegisterShellHook call site; normalized to containing function
    0x1402AC094,  # another RegisterShellHook call site
)


def resolve_target_functions():
    starts = set()
    for name in TARGET_NAMES:
        ea = ida_name.get_name_ea(ida_idaapi.BADADDR, name)
        if ea != ida_idaapi.BADADDR:
            func = ida_funcs.get_func(ea)
            starts.add(func.start_ea if func else ea)
    for ea in TARGET_ADDRESSES:
        func = ida_funcs.get_func(ea)
        starts.add(func.start_ea if func else ea)

    rows = []
    for start in sorted(starts):
        rows.append(
            {
                "function": function_record(start),
                "callers": callers_of(start),
                "direct_calls": direct_calls_from(start),
                "disassembly": disassembly_for_function(start),
                "pseudocode": decompile_function(start),
            }
        )
    return rows


IMPORTANT_IMPORTS = {
    "CoCreateInstance",
    "CommandLineToArgvW",
    "CreateWindowInBand",
    "DwmRegisterThumbnail",
    "RegisterShellHook",
    "SHChangeNotifyRegister",
    "SHChangeNotifyDeregister",
    "SHCreateDesktop",
    "SHDesktopMessageLoop",
    "ShellDDEInit",
}


def important_import_xrefs():
    results = []
    for module_index in range(ida_nalt.get_import_module_qty()):
        module_name = ida_nalt.get_import_module_name(module_index)

        def callback(ea, name, ordinal):
            if name in IMPORTANT_IMPORTS:
                results.append(
                    {
                        "module": module_name,
                        "name": name,
                        "ordinal": ordinal,
                        "iat_address": hex_ea(ea),
                        "xrefs": callers_of(ea),
                    }
                )
            return True

        ida_nalt.enum_import_names(module_index, callback)
    return results


KEY_TERMS = (
    "/FACTORY",
    "/ROOT",
    "/SELECT",
    "/SEPARATE",
    "Shell_TrayWnd",
    "Progman",
    "CabinetWClass",
    "TaskbarCreated",
    "SHELLHOOK",
    "TrayNotifyWnd",
)


def find_all_bytes(pattern, start_ea, end_ea, maximum=100):
    hits = []
    cursor = start_ea
    while cursor < end_ea and len(hits) < maximum:
        found = ida_bytes.find_bytes(pattern, cursor, range_end=end_ea)
        if found == ida_idaapi.BADADDR:
            break
        hits.append(found)
        cursor = found + max(1, len(pattern))
    return hits


def pointer_slots_to(target_ea, min_ea, max_ea):
    if not ida_ida.inf_is_64bit():
        return []
    pattern = int(target_ea).to_bytes(8, "little")
    return find_all_bytes(pattern, min_ea, max_ea, maximum=100)


def xref_records(ea):
    records = []
    for xref in idautils.XrefsTo(ea, 0):
        record = function_record(xref.frm)
        record["xref_from"] = hex_ea(xref.frm)
        record["xref_type"] = int(xref.type)
        records.append(record)
    return records


def key_string_xrefs():
    min_ea = ida_ida.inf_get_min_ea()
    max_ea = ida_ida.inf_get_max_ea()
    results = []
    seen = set()
    for term in KEY_TERMS:
        for encoding in ("ascii", "utf-16le"):
            pattern = term.encode(encoding)
            for found in find_all_bytes(pattern, min_ea, max_ea):
                key = (term, encoding, found)
                if key in seen:
                    continue
                seen.add(key)
                pointer_slots = []
                for slot in pointer_slots_to(found, min_ea, max_ea):
                    pointer_slots.append(
                        {
                            "address": hex_ea(slot),
                            "xrefs": xref_records(slot),
                        }
                    )
                results.append(
                    {
                        "term": term,
                        "encoding": encoding,
                        "address": hex_ea(found),
                        "direct_xrefs": xref_records(found),
                        "pointer_slots": pointer_slots,
                    }
                )
    return results


def all_named_functions():
    rows = []
    for ea in idautils.Functions():
        name = ida_name.get_name(ea)
        if name and not name.startswith("sub_"):
            rows.append({"address": hex_ea(ea), "name": name})
    return rows


def main():
    evidence = {
        "schema": 2,
        "input_file": ida_nalt.get_input_file_path(),
        "image_base": hex_ea(ida_nalt.get_imagebase()),
        "auto_analysis_state": int(ida_auto.get_auto_state()),
        "function_count": sum(1 for _ in idautils.Functions()),
        "target_functions": resolve_target_functions(),
        "important_import_xrefs": important_import_xrefs(),
        "key_string_xrefs": key_string_xrefs(),
        "all_named_functions": all_named_functions(),
    }

    os.makedirs(os.path.dirname(OUTPUT_PATH), exist_ok=True)
    with open(OUTPUT_PATH, "w", encoding="utf-8") as stream:
        json.dump(evidence, stream, ensure_ascii=False, indent=2)
    print(f"Explorer deep evidence written to {OUTPUT_PATH}")


try:
    with ida_kernwin.disabled_script_timeout_t():
        main()
except Exception:
    with open(OUTPUT_PATH + ".error.txt", "w", encoding="utf-8") as stream:
        stream.write(traceback.format_exc())
    raise
