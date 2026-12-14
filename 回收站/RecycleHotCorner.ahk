#Requires AutoHotkey v2.0
#SingleInstance Force
#NoTrayIcon
#Warn

; 左上角回收站热区、右上角青柠起始页热区：边长约 160 像素。
; 平时窗口保持隐藏；只有从桌面或文件资源管理器拖动到左上角时才显示。

CoordMode("Mouse", "Screen")
DetectHiddenWindows(true)

global ZoneSize := 160
; UI 自定义：透明度范围 1-255，数值越小越淡。
global BorderOpacity := 55
global BorderRadius := 20
global BorderOuterColor := "7A333A"
global BorderMiddleColor := "A9444D"
global BorderInnerColor := "D45A64"
global ZoneX := 0
global ZoneY := 0
global LimeZoneX := 0
global LimeZoneY := 0
global LimeStartAppId := "www.limestart.cn-F27B5FC7_xmtnbjq739hr0!App"
global LimeStartUrl := "https://limestart.cn/"
global DragCandidate := false
global DragMoved := false
global DragStartX := 0
global DragStartY := 0
global DropZoneVisible := false
global DropInProgress := false
global DropGui := 0
global BorderGui := 0
global InstanceMutex := 0

OnError(HandleUnhandledError)
OnExit(CleanupHotCorner)
OnMessage(0x007E, HandleDisplayChange) ; WM_DISPLAYCHANGE

try InitializeHotCorner()
catch as err {
    WriteErrorLog(err, "初始化")
    ExitApp(1)
}

InitializeHotCorner()
{
    global DropGui, BorderGui, InstanceMutex
    global ZoneX, ZoneY, ZoneSize, BorderRadius, BorderOpacity
    global BorderOuterColor, BorderMiddleColor, BorderInnerColor

    ; 跨脚本路径的单实例锁，避免源码实例和部署实例同时拦截鼠标。
    InstanceMutex := DllCall(
        "CreateMutexW",
        "Ptr", 0,
        "Int", true,
        "WStr", "Local\DIYWindows.RecycleHotCorner.Instance",
        "Ptr"
    )
    if !InstanceMutex
        throw OSError(A_LastError)
    if A_LastError = 183 {
        DllCall("CloseHandle", "Ptr", InstanceMutex)
        InstanceMutex := 0
        ExitApp(0)
    }

    UpdateZoneBounds()

    ; DropGui 只负责接收文件，透明度设为 3，肉眼基本不可见但仍可接收拖放。
    DropGui := Gui("+AlwaysOnTop -Caption +ToolWindow +E0x08000000", "回收站热角")
    DropGui.MarginX := 0
    DropGui.MarginY := 0
    DropGui.BackColor := "101010"
    DropGui.OnEvent("DropFiles", RecycleDroppedFiles)
    DropGui.Show("x" ZoneX " y" ZoneY " w" ZoneSize " h" ZoneSize " Hide")
    WinSetTransparent(3, "ahk_id " DropGui.Hwnd)
    WinSetRegion("0-0 W" ZoneSize " H" ZoneSize " R" BorderRadius "-" BorderRadius, "ahk_id " DropGui.Hwnd)

    ; BorderGui 只负责显示淡红色边框，并设置为鼠标穿透。
    BorderGui := Gui("+AlwaysOnTop -Caption +ToolWindow +E0x08000020", "回收站热角边框")
    BorderGui.MarginX := 0
    BorderGui.MarginY := 0
    BorderGui.BackColor := "010101"

    ; 三层由暗到亮的细线形成克制的内侧泛光。
    BorderGui.AddText("x0 y0 w" ZoneSize " h1 Background" BorderOuterColor)
    BorderGui.AddText("x0 y" (ZoneSize - 1) " w" ZoneSize " h1 Background" BorderOuterColor)
    BorderGui.AddText("x0 y0 w1 h" ZoneSize " Background" BorderOuterColor)
    BorderGui.AddText("x" (ZoneSize - 1) " y0 w1 h" ZoneSize " Background" BorderOuterColor)

    BorderGui.AddText("x1 y1 w" (ZoneSize - 2) " h1 Background" BorderMiddleColor)
    BorderGui.AddText("x1 y" (ZoneSize - 2) " w" (ZoneSize - 2) " h1 Background" BorderMiddleColor)
    BorderGui.AddText("x1 y1 w1 h" (ZoneSize - 2) " Background" BorderMiddleColor)
    BorderGui.AddText("x" (ZoneSize - 2) " y1 w1 h" (ZoneSize - 2) " Background" BorderMiddleColor)

    BorderGui.AddText("x2 y2 w" (ZoneSize - 4) " h2 Background" BorderInnerColor)
    BorderGui.AddText("x2 y" (ZoneSize - 4) " w" (ZoneSize - 4) " h2 Background" BorderInnerColor)
    BorderGui.AddText("x2 y2 w2 h" (ZoneSize - 4) " Background" BorderInnerColor)
    BorderGui.AddText("x" (ZoneSize - 4) " y2 w2 h" (ZoneSize - 4) " Background" BorderInnerColor)

    BorderGui.Show("x" ZoneX " y" ZoneY " w" ZoneSize " h" ZoneSize " Hide")
    WinSetTransColor("010101 " BorderOpacity, "ahk_id " BorderGui.Hwnd)
    WinSetRegion("0-0 W" ZoneSize " H" ZoneSize " R" BorderRadius "-" BorderRadius, "ahk_id " BorderGui.Hwnd)

    ; 明确保持脚本持久运行；#NoTrayIcon 确保通知区域完全无图标。
    Persistent(true)
}

HandleUnhandledError(err, mode)
{
    WriteErrorLog(err, mode)
    ExitApp(1)
    return true
}

WriteErrorLog(err, mode)
{
    try {
        logDirectory := EnvGet("LOCALAPPDATA") "\DIYWindows\RecycleHotCorner\logs"
        DirCreate(logDirectory)
        logPath := logDirectory "\last-error.log"
        if FileExist(logPath) && FileGetSize(logPath) > 262144
            FileDelete(logPath)
        details := FormatTime(, "yyyy-MM-dd HH:mm:ss") " [" mode "]`r`n"
            . "Message: " err.Message "`r`n"
            . "What: " err.What "`r`n"
            . "Line: " err.Line "`r`n`r`n"
        FileAppend(details, logPath, "UTF-8")
    }
}

HandleDisplayChange(*)
{
    global DropGui, BorderGui, ZoneX, ZoneY, ZoneSize
    UpdateZoneBounds()
    try DropGui.Move(ZoneX, ZoneY, ZoneSize, ZoneSize)
    try BorderGui.Move(ZoneX, ZoneY, ZoneSize, ZoneSize)
}

CleanupHotCorner(*)
{
    global InstanceMutex
    if InstanceMutex {
        DllCall("ReleaseMutex", "Ptr", InstanceMutex)
        DllCall("CloseHandle", "Ptr", InstanceMutex)
        InstanceMutex := 0
    }
}

; 精准硬件轴体防连击滤抖（仅针对实测出现物理弹片双击的 Backspace 与 O 键）。
; 仅拦截“松开后 < 45ms 内再次物理触发”的回弹抖动：
; - 单敲 / 正常快敲 (>130ms) 0ms 额外延迟直通
; - 长按 Backspace 连续删除 (无 KeyUp) 100% 丝滑放行
; - 组合键 (Shift+O / Ctrl+O / Ctrl+Backspace 等) 通过 {Blind} 完美透传
global DebounceMs := 45
global DebounceState := Map(
    "Backspace", { isDown: false, lastUp: 0 },
    "o",         { isDown: false, lastUp: 0 }
)

$*Backspace::HandleDebouncedKeyDown("Backspace", "{Backspace}")
$*Backspace Up::HandleDebouncedKeyUp("Backspace", "{Backspace}")
$*o::HandleDebouncedKeyDown("o", "o")
$*o Up::HandleDebouncedKeyUp("o", "o")

HandleDebouncedKeyDown(keyName, sendKey)
{
    global DebounceMs, DebounceState
    st := DebounceState[keyName]
    now := A_TickCount

    ; 长按不放产生的系统自动重复（未经历 KeyUp），直接无感放行
    if st.isDown {
        Send("{Blind}{" Trim(sendKey, "{}") " DownR}")
        return
    }

    ; 刚松开不到 45ms 又瞬间触发 -> 物理弹片回弹抖动，静默吞掉
    if (st.lastUp > 0 && (now - st.lastUp) < DebounceMs) {
        return
    }

    st.isDown := true
    Send("{Blind}{" Trim(sendKey, "{}") " DownR}")
}

HandleDebouncedKeyUp(keyName, sendKey)
{
    global DebounceState
    st := DebounceState[keyName]
    if st.isDown {
        st.isDown := false
        st.lastUp := A_TickCount
        Send("{Blind}{" Trim(sendKey, "{}") " Up}")
    }
}

; 从桌面或文件资源管理器开始按住左键时，才进入拖动候选状态。
~LButton::
{
    global DragCandidate, DragMoved, DragStartX, DragStartY, DropInProgress

    if DropInProgress
        return

    MouseGetPos(&mouseX, &mouseY, &windowUnderMouse)
    if !IsExplorerWindow(windowUnderMouse)
        return

    SetTimer(HideDropZone, 0)
    DragCandidate := true
    DragMoved := false
    DragStartX := mouseX
    DragStartY := mouseY
    SetTimer(WatchDrag, 12)
}

; 右键只在真正指向桌面（未被应用/游戏窗口遮挡）且位于两个顶部热区内时才接管；
; 在任何应用、浏览器、普通文件夹或游戏中一律放行原生右键，防止指针穿层误触发。
#HotIf PointerIsInRecycleHotCorner() && !GetKeyState("LButton", "P")
RButton::OpenNativeRecycleBin()
#HotIf

#HotIf PointerIsInLimeHotCorner() && !GetKeyState("LButton", "P")
RButton::OpenLimeStart()
#HotIf

WatchDrag()
{
    global DragCandidate, DragMoved, DragStartX, DragStartY, DropZoneVisible

    if !DragCandidate {
        SetTimer(WatchDrag, 0)
        return
    }

    if !GetKeyState("LButton", "P") {
        DragCandidate := false
        DragMoved := false
        SetTimer(WatchDrag, 0)

        ; 给 Windows 的投放消息留出时间；正常情况下用户感觉不到延迟。
        if DropZoneVisible
            SetTimer(HideDropZone, -180)
        return
    }

    MouseGetPos(&mouseX, &mouseY)

    if !DragMoved {
        dragThresholdX := Max(2, Ceil(DllCall("GetSystemMetrics", "Int", 68) / 2))
        dragThresholdY := Max(2, Ceil(DllCall("GetSystemMetrics", "Int", 69) / 2))

        if Abs(mouseX - DragStartX) < dragThresholdX
            && Abs(mouseY - DragStartY) < dragThresholdY
            return

        DragMoved := true
    }

    if PointIsInHotCorner(mouseX, mouseY)
        ShowDropZone()
    else if DropZoneVisible
        HideDropZone()
}

ShowDropZone()
{
    global DropGui, BorderGui, DropZoneVisible, ZoneX, ZoneY, ZoneSize

    if DropZoneVisible
        return

    SetTimer(HideDropZone, 0)
    DropZoneVisible := true
    DropGui.Show("x" ZoneX " y" ZoneY " w" ZoneSize " h" ZoneSize " NA")
    BorderGui.Show("x" ZoneX " y" ZoneY " w" ZoneSize " h" ZoneSize " NA")
}

HideDropZone()
{
    global DropGui, BorderGui, DropZoneVisible, DropInProgress

    if DropInProgress || !DropZoneVisible
        return

    DropGui.Hide()
    BorderGui.Hide()
    DropZoneVisible := false
}

RecycleDroppedFiles(GuiObj, GuiCtrlObj, FileArray, X, Y)
{
    global BorderGui, DragCandidate, DragMoved, DropZoneVisible, DropInProgress

    DropInProgress := true
    DragCandidate := false
    DragMoved := false
    SetTimer(WatchDrag, 0)
    SetTimer(HideDropZone, 0)

    for filePath in FileArray {
        try FileRecycle(filePath)
        catch {
            ; 保持界面安静；Windows 无法回收时不额外弹出脚本提示。
        }
    }

    GuiObj.Hide()
    BorderGui.Hide()
    DropZoneVisible := false
    DropInProgress := false
}

OpenNativeRecycleBin(*)
{
    Run("explorer.exe shell:RecycleBinFolder")
}

OpenLimeStart(*)
{
    global LimeStartAppId, LimeStartUrl

    ; 优先启动 Edge 已安装的站点应用，以保留独立窗口、登录状态和应用设置。
    ; 先查固定应用 ID，再按显示名称查找，兼容 Edge 重新注册后 ID 变化。
    try {
        shellApp := ComObject("Shell.Application")
        appsFolder := shellApp.NameSpace("shell:AppsFolder")
        installedApp := appsFolder.ParseName(LimeStartAppId)
        if installedApp {
            installedApp.InvokeVerb()
            return
        }

        for appItem in appsFolder.Items {
            if appItem.Name = "青柠起始页" {
                appItem.InvokeVerb()
                return
            }
        }
    } catch {
        ; Shell 应用目录不可用时继续使用网址后备方案。
    }

    ; 应用已卸载时，退回到 Edge 中打开青柠起始页网址。
    Run("microsoft-edge:" LimeStartUrl)
}

PointerIsInRecycleHotCorner()
{
    MouseGetPos(&mouseX, &mouseY, &windowUnderMouse)
    if !PointIsInHotCorner(mouseX, mouseY)
        return false
    return IsPointerOnDesktop(windowUnderMouse)
}

PointerIsInLimeHotCorner()
{
    global LimeZoneX, LimeZoneY, ZoneSize
    MouseGetPos(&mouseX, &mouseY, &windowUnderMouse)
    if !(mouseX >= LimeZoneX
        && mouseX < LimeZoneX + ZoneSize
        && mouseY >= LimeZoneY
        && mouseY < LimeZoneY + ZoneSize)
        return false
    return IsPointerOnDesktop(windowUnderMouse)
}

IsPointerOnDesktop(windowHandle)
{
    if !windowHandle
        return false

    ; 1. 若当前前台为非桌面的全屏游戏/全屏应用，一律禁止触发热角。
    if IsFullscreenAppActive()
        return false

    ; 2. 严格校验鼠标正下方的最顶层窗口必须是桌面本身（兼容 Wallpaper Engine 壁纸层）。
    try {
        winClass := WinGetClass("ahk_id " windowHandle)
        procName := StrLower(WinGetProcessName("ahk_id " windowHandle))
    } catch {
        return false
    }

    if (procName = "explorer.exe" && (winClass = "Progman" || winClass = "WorkerW"))
        return true

    if (procName = "webwallpaper64.exe" || procName = "wallpaper64.exe" || procName = "wallpaper32.exe")
        return true

    return false
}

IsFullscreenAppActive()
{
    activeWin := WinExist("A")
    if !activeWin
        return false

    try {
        activeClass := WinGetClass("ahk_id " activeWin)
        activeProc := StrLower(WinGetProcessName("ahk_id " activeWin))
        if (activeProc = "explorer.exe" && (activeClass = "Progman" || activeClass = "WorkerW" || activeClass = "Shell_TrayWnd"))
            return false
        if (activeProc = "webwallpaper64.exe" || activeProc = "wallpaper64.exe" || activeProc = "wallpaper32.exe")
            return false

        WinGetPos(&ax, &ay, &aw, &ah, "ahk_id " activeWin)
        MonitorGet(1, &mLeft, &mTop, &mRight, &mBottom)
        mW := mRight - mLeft
        mH := mBottom - mTop
        ; 覆盖主显示器全屏（含无边框全屏游戏）时视为全屏应用
        return (ax <= mLeft + 2 && ay <= mTop + 2 && aw >= mW - 4 && ah >= mH - 4)
    } catch {
        return false
    }
}

PointIsInHotCorner(mouseX, mouseY)
{
    global ZoneX, ZoneY, ZoneSize
    return mouseX >= ZoneX
        && mouseX < ZoneX + ZoneSize
        && mouseY >= ZoneY
        && mouseY < ZoneY + ZoneSize
}

IsExplorerWindow(windowHandle)
{
    if !windowHandle
        return false

    try return StrLower(WinGetProcessName("ahk_id " windowHandle)) = "explorer.exe"
    catch
        return false
}

UpdateZoneBounds()
{
    global ZoneX, ZoneY, LimeZoneX, LimeZoneY, ZoneSize
    MonitorGet(1, &monitorLeft, &monitorTop, &monitorRight, &monitorBottom)
    ZoneX := monitorLeft
    ZoneY := monitorTop
    LimeZoneX := monitorRight - ZoneSize
    LimeZoneY := monitorTop
}
