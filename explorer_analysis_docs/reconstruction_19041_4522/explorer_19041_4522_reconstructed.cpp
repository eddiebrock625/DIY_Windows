// Unified analysis-source entry point for explorer.exe 10.0.19041.4522.
//
// This is a static reconstruction of externally visible contracts and core
// control flow. It is intentionally not presented as Microsoft's original
// source and is not expected to compile without analyst-defined interface
// declarations and implementations for unresolved private components.

#include "private_api_contracts.h"

// The reconstruction is split by subsystem to preserve evidence boundaries.
#include "command_line_reconstructed.cpp"
#include "shell_host_reconstructed.cpp"
#include "window_dispatch_reconstructed.cpp"
#include "tray_host_reconstructed.cpp"
#include "tray_interfaces_reconstructed.cpp"
#include "tray_lifecycle_reconstructed.cpp"
#include "taskband_reconstructed.cpp"
#include "task_window_reconstructed.cpp"
#include "tray_thumbnail_reconstructed.cpp"
