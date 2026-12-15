#Requires -Version 7.0

[CmdletBinding()]
param(
    [string]$Binary = "target/debug/viewr.exe",
    [ValidateRange(5, 120)]
    [int]$TimeoutSeconds = 60,
    [ValidateRange(30, 600)]
    [int]$SuiteTimeoutSeconds = 600,
    [string]$GExiv2Python = ""
)

$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest
$script:SuiteDeadline = [DateTime]::UtcNow.AddSeconds($SuiteTimeoutSeconds)

if ([Environment]::OSVersion.Platform -ne [PlatformID]::Win32NT) {
    throw "the native UI Automation smoke test requires Windows"
}

Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes

if (-not ("ViewrAccessibilityNativeMethods" -as [type])) {
    Add-Type @"
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

public static class ViewrAccessibilityNativeMethods {
    public delegate bool EnumWindowsProc(IntPtr hwnd, IntPtr lParam);

    [StructLayout(LayoutKind.Sequential)]
    public struct Rect {
        public int Left;
        public int Top;
        public int Right;
        public int Bottom;
    }

    [DllImport("user32.dll")]
    private static extern bool EnumWindows(EnumWindowsProc callback, IntPtr lParam);

    [DllImport("user32.dll")]
    private static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint processId);

    [DllImport("kernel32.dll")]
    private static extern uint GetCurrentThreadId();

    [DllImport("user32.dll", SetLastError = true)]
    private static extern bool AttachThreadInput(uint sourceThread, uint targetThread, bool attach);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern int GetWindowText(IntPtr hwnd, StringBuilder text, int capacity);

    [DllImport("user32.dll")]
    public static extern bool IsWindowVisible(IntPtr hwnd);

    [DllImport("user32.dll")]
    public static extern bool PostMessage(IntPtr hwnd, uint message, IntPtr wParam, IntPtr lParam);

    [DllImport("user32.dll")]
    private static extern uint MapVirtualKey(uint code, uint mapType);

    [StructLayout(LayoutKind.Sequential)]
    private struct MouseInput {
        public int Dx;
        public int Dy;
        public uint MouseData;
        public uint Flags;
        public uint Time;
        public UIntPtr ExtraInfo;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct KeyboardInput {
        public ushort VirtualKey;
        public ushort ScanCode;
        public uint Flags;
        public uint Time;
        public UIntPtr ExtraInfo;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct HardwareInput {
        public uint Message;
        public ushort ParameterLow;
        public ushort ParameterHigh;
    }

    [StructLayout(LayoutKind.Explicit)]
    private struct InputValue {
        [FieldOffset(0)] public MouseInput Mouse;
        [FieldOffset(0)] public KeyboardInput Keyboard;
        [FieldOffset(0)] public HardwareInput Hardware;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct Input {
        public uint Type;
        public InputValue Value;
    }

    [DllImport("user32.dll", SetLastError = true)]
    private static extern uint SendInput(uint count, Input[] inputs, int size);

    [DllImport("user32.dll")]
    private static extern bool SetForegroundWindow(IntPtr hwnd);

    [DllImport("user32.dll")]
    private static extern bool BringWindowToTop(IntPtr hwnd);

    [DllImport("user32.dll")]
    private static extern IntPtr GetForegroundWindow();

    [StructLayout(LayoutKind.Sequential)]
    private struct Point { public int X; public int Y; }

    [DllImport("user32.dll")]
    private static extern bool SetPhysicalCursorPos(int x, int y);

    [DllImport("user32.dll")]
    private static extern bool GetPhysicalCursorPos(out Point point);

    [DllImport("user32.dll")]
    private static extern IntPtr WindowFromPhysicalPoint(Point point);

    private static bool FocusWindowForInput(IntPtr hwnd) {
        if (GetForegroundWindow() == hwnd) return true;

        var currentThread = GetCurrentThreadId();
        uint ignoredProcessId;
        var foregroundThread = GetWindowThreadProcessId(
            GetForegroundWindow(),
            out ignoredProcessId
        );
        var attached = foregroundThread != 0 &&
            foregroundThread != currentThread &&
            AttachThreadInput(currentThread, foregroundThread, true);
        try {
            BringWindowToTop(hwnd);
            SetForegroundWindow(hwnd);
        }
        finally {
            if (attached) {
                AttachThreadInput(currentThread, foregroundThread, false);
            }
        }

        for (var attempt = 0; attempt < 50 && GetForegroundWindow() != hwnd; attempt++) {
            Thread.Sleep(10);
        }
        return GetForegroundWindow() == hwnd;
    }

    [DllImport("user32.dll", SetLastError = true)]
    private static extern bool GetClientRect(IntPtr hwnd, out Rect rect);

    public static int[] ClientSize(IntPtr hwnd) {
        Rect rect;
        if (!GetClientRect(hwnd, out rect)) {
            throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
        }
        return new[] { rect.Right - rect.Left, rect.Bottom - rect.Top };
    }

    public static IntPtr[] WindowsForProcess(uint processId) {
        var result = new List<IntPtr>();
        EnumWindows(delegate(IntPtr hwnd, IntPtr lParam) {
            uint owner;
            GetWindowThreadProcessId(hwnd, out owner);
            if (owner == processId) result.Add(hwnd);
            return true;
        }, IntPtr.Zero);
        return result.ToArray();
    }

    public static bool WindowBelongsToProcess(IntPtr hwnd, uint processId) {
        uint owner;
        GetWindowThreadProcessId(hwnd, out owner);
        return owner == processId;
    }

    public static string WindowText(IntPtr hwnd) {
        var text = new StringBuilder(512);
        GetWindowText(hwnd, text, text.Capacity);
        return text.ToString();
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct CursorInfo {
        public uint Size;
        public uint Flags;
        public IntPtr Handle;
        public int X;
        public int Y;
    }

    [DllImport("user32.dll", SetLastError = true)]
    private static extern bool GetCursorInfo(ref CursorInfo info);

    [StructLayout(LayoutKind.Sequential)]
    public struct CursorImage {
        public bool IsIcon;
        public uint HotspotX;
        public uint HotspotY;
        public IntPtr Mask;
        public IntPtr Color;
    }

    [DllImport("user32.dll", SetLastError = true)]
    private static extern bool GetIconInfo(IntPtr icon, out CursorImage image);

    [DllImport("gdi32.dll")]
    public static extern bool DeleteObject(IntPtr bitmap);

    [DllImport("user32.dll")]
    public static extern uint GetDpiForWindow(IntPtr hwnd);

    public static bool TryGetCursorImage(out CursorImage image) {
        image = default(CursorImage);
        var info = new CursorInfo { Size = (uint)Marshal.SizeOf<CursorInfo>() };
        if (!GetCursorInfo(ref info)) {
            throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
        }
        if ((info.Flags & 1) == 0 || info.Handle == IntPtr.Zero) return false;
        if (!GetIconInfo(info.Handle, out image)) {
            throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
        }
        return true;
    }

    public static bool HoverScreenPoint(IntPtr hwnd, int x, int y) {
        // UIA bounds are physical pixels even when the test host is DPI-unaware.
        if (!FocusWindowForInput(hwnd) || !SetPhysicalCursorPos(x, y)) return false;
        if (WindowFromPhysicalPoint(new Point { X = x, Y = y }) != hwnd) return false;
        // Real mouse motion wakes cursor presentation on keyboard-only CI desktops
        // and produces a move event even if the requested point was already current.
        var inputs = new[] {
            new Input { Type = 0, Value = new InputValue { Mouse = new MouseInput { Dx = 1, Flags = 0x0001 } } },
            new Input { Type = 0, Value = new InputValue { Mouse = new MouseInput { Dx = -1, Flags = 0x0001 } } }
        };
        return SendInput(2, inputs, Marshal.SizeOf<Input>()) == 2 &&
            SetPhysicalCursorPos(x, y) &&
            WindowFromPhysicalPoint(new Point { X = x, Y = y }) == hwnd;
    }

    public static bool SendKeyPress(IntPtr hwnd, ushort virtualKey) {
        if (!FocusWindowForInput(hwnd)) {
            return PostKeyPress(hwnd, virtualKey);
        }
        var inputs = new[] {
            new Input {
                Type = 1,
                Value = new InputValue {
                    Keyboard = new KeyboardInput { VirtualKey = virtualKey }
                }
            },
            new Input {
                Type = 1,
                Value = new InputValue {
                    Keyboard = new KeyboardInput {
                        VirtualKey = virtualKey,
                        Flags = 0x0002
                    }
                }
            }
        };
        var sent = SendInput((uint)inputs.Length, inputs, Marshal.SizeOf<Input>());
        if (sent == (uint)inputs.Length) return true;
        return sent == 0 && PostKeyPress(hwnd, virtualKey);
    }

    public static bool SendControlKeyPress(IntPtr hwnd, ushort virtualKey) {
        if (!FocusWindowForInput(hwnd)) return false;
        var keys = new ushort[] { 0x11, virtualKey, virtualKey, 0x11 };
        var inputs = new Input[keys.Length];
        for (var index = 0; index < keys.Length; index++) {
            inputs[index] = new Input {
                Type = 1,
                Value = new InputValue {
                    Keyboard = new KeyboardInput {
                        VirtualKey = keys[index],
                        Flags = index >= 2 ? 0x0002u : 0u
                    }
                }
            };
        }
        return SendInput((uint)inputs.Length, inputs, Marshal.SizeOf<Input>()) == inputs.Length;
    }

    public static bool ClickScreenPoint(IntPtr hwnd, int screenX, int screenY) {
        if (!HoverScreenPoint(hwnd, screenX, screenY)) return false;
        Thread.Sleep(20);
        var inputs = new[] {
            new Input {
                Type = 0,
                Value = new InputValue {
                    Mouse = new MouseInput { Flags = 0x0002 }
                }
            },
            new Input {
                Type = 0,
                Value = new InputValue {
                    Mouse = new MouseInput { Flags = 0x0004 }
                }
            }
        };
        return SendInput((uint)inputs.Length, inputs, Marshal.SizeOf<Input>()) ==
            (uint)inputs.Length;
    }

    public static bool ScrollScreenPoint(IntPtr hwnd, int screenX, int screenY, int delta) {
        if (!HoverScreenPoint(hwnd, screenX, screenY)) return false;
        var inputs = new[] {
            new Input {
                Type = 0,
                Value = new InputValue {
                    Mouse = new MouseInput { MouseData = unchecked((uint)delta), Flags = 0x0800 }
                }
            }
        };
        return SendInput(1, inputs, Marshal.SizeOf<Input>()) == 1;
    }

    public static bool SendLeftButton(IntPtr hwnd, bool pressed) {
        if (pressed && (!FocusWindowForInput(hwnd) ||
            !GetPhysicalCursorPos(out var point) || WindowFromPhysicalPoint(point) != hwnd)) return false;
        var inputs = new[] {
            new Input {
                Type = 0,
                Value = new InputValue {
                    Mouse = new MouseInput { Flags = pressed ? 0x0002u : 0x0004u }
                }
            }
        };
        return SendInput(1, inputs, Marshal.SizeOf<Input>()) == 1;
    }

    private static bool PostKeyPress(IntPtr hwnd, ushort virtualKey) {
        const uint keyDown = 0x0100;
        const uint keyUp = 0x0101;
        const uint character = 0x0102;
        var scanCode = MapVirtualKey(virtualKey, 0);
        var characterCode = MapVirtualKey(virtualKey, 2) & 0x7FFFFFFF;
        var down = new IntPtr(1L | ((long)scanCode << 16));
        var up = new IntPtr(
            1L | ((long)scanCode << 16) | (1L << 30) | (1L << 31)
        );
        if (!PostMessage(hwnd, keyDown, new IntPtr(virtualKey), down)) return false;
        if (
            characterCode != 0 &&
            !PostMessage(hwnd, character, new IntPtr(characterCode), down)
        ) return false;
        return PostMessage(hwnd, keyUp, new IntPtr(virtualKey), up);
    }
}
"@
}

function Get-ApplicationWindow {
    foreach ($candidate in [ViewrAccessibilityNativeMethods]::WindowsForProcess($script:Process.Id)) {
        if (
            [ViewrAccessibilityNativeMethods]::IsWindowVisible($candidate) -and
            [ViewrAccessibilityNativeMethods]::WindowText($candidate) -eq "viewr"
        ) {
            return $candidate
        }
    }
    return [IntPtr]::Zero
}

function Get-ApplicationClientSize {
    $size = [ViewrAccessibilityNativeMethods]::ClientSize($script:Window)
    return [pscustomobject]@{
        Width = $size[0]
        Height = $size[1]
    }
}

function Get-CursorFingerprint {
    $image = [ViewrAccessibilityNativeMethods+CursorImage]::new()
    if (-not [ViewrAccessibilityNativeMethods]::TryGetCursorImage([ref]$image)) {
        return $null
    }
    try {
        if ($image.Color -eq [IntPtr]::Zero) { return $null }
        $bitmap = [Drawing.Bitmap]::FromHbitmap($image.Color)
        try {
            if ($bitmap.Width -gt 256 -or $bitmap.Height -gt 256) {
                throw 'native test cursor exceeded its bounded capture size'
            }
            $pixels = [byte[]]::new($bitmap.Width * $bitmap.Height * 4)
            $offset = 0
            for ($y = 0; $y -lt $bitmap.Height; $y++) {
                for ($x = 0; $x -lt $bitmap.Width; $x++) {
                    $pixel = $bitmap.GetPixel($x, $y)
                    $pixels[$offset++] = $pixel.R
                    $pixels[$offset++] = $pixel.G
                    $pixels[$offset++] = $pixel.B
                    $pixels[$offset++] = $pixel.A
                }
            }
            $digest = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($pixels))
            return "$($bitmap.Width)x$($bitmap.Height)@$($image.HotspotX),$($image.HotspotY):$digest"
        }
        finally { $bitmap.Dispose() }
    }
    finally {
        [void][ViewrAccessibilityNativeMethods]::DeleteObject($image.Mask)
        [void][ViewrAccessibilityNativeMethods]::DeleteObject($image.Color)
    }
}

function Wait-ForResult {
    param(
        [Parameter(Mandatory)]
        [scriptblock]$Probe,
        [Parameter(Mandatory)]
        [string]$Description
    )

    $operationDeadline = [DateTime]::UtcNow.AddSeconds($TimeoutSeconds)
    $deadline = if ($operationDeadline -lt $script:SuiteDeadline) {
        $operationDeadline
    }
    else {
        $script:SuiteDeadline
    }
    while ([DateTime]::UtcNow -lt $deadline) {
        if ($script:Process.HasExited) {
            throw "viewr exited before $Description (exit $($script:Process.ExitCode))"
        }
        try {
            $result = & $Probe
            if ($null -ne $result -and $result -ne [IntPtr]::Zero) {
                return $result
            }
        }
        catch [System.Windows.Automation.ElementNotAvailableException] {
            # The tree can be replaced between a query and an action. Retry from
            # the current root rather than treating a valid update as a failure.
        }
        Start-Sleep -Milliseconds 100
    }
    if ([DateTime]::UtcNow -ge $script:SuiteDeadline) {
        $treeSummary = Get-TreeSummary
        throw (
            "accessibility smoke suite exceeded its $SuiteTimeoutSeconds second deadline " +
            "while waiting for $Description; accessible tree: $treeSummary"
        )
    }
    $treeSummary = Get-TreeSummary
    throw "timed out waiting for $Description; accessible tree: $treeSummary"
}

function Get-TreeSummary {
    if ($script:Window -eq [IntPtr]::Zero) {
        return "window unavailable"
    }
    try {
        $root = [System.Windows.Automation.AutomationElement]::FromHandle($script:Window)
        $nodes = $root.FindAll(
            [System.Windows.Automation.TreeScope]::Subtree,
            [System.Windows.Automation.Condition]::TrueCondition
        )
        $names = [Collections.Generic.List[string]]::new()
        for ($index = 0; $index -lt $nodes.Count; $index++) {
            $name = $nodes.Item($index).Current.Name
            if (-not [string]::IsNullOrWhiteSpace($name)) {
                $names.Add($name)
            }
        }
        return $names -join ", "
    }
    catch {
        return "tree unavailable"
    }
}

function Get-Element {
    param(
        [Parameter(Mandatory)]
        [string]$Name,
        [System.Windows.Automation.ControlType]$ControlType,
        [switch]$Prefix,
        [System.Windows.Automation.AutomationElement]$Root
    )

    $applicationRoot = [System.Windows.Automation.AutomationElement]::FromHandle(
        $script:Window
    )
    $scopeBounds = if ($null -ne $Root) {
        $Root.Current.BoundingRectangle
    }
    else {
        $null
    }
    # The modal dialog is the content container, exposed to UIA as a window.
    # Its bounds cover the controls. Scope a modal query to that rectangle so
    # a same-named control outside the dialog is not treated as part of it.
    $nodes = $applicationRoot.FindAll(
        [System.Windows.Automation.TreeScope]::Subtree,
        [System.Windows.Automation.Condition]::TrueCondition
    )
    for ($index = 0; $index -lt $nodes.Count; $index++) {
        $node = $nodes.Item($index)
        $currentName = [string]$node.Current.Name
        $nameMatches = if ($Prefix) {
            $currentName.StartsWith($Name, [StringComparison]::Ordinal)
        }
        else {
            $currentName -eq $Name
        }
        $typeMatches = $null -eq $ControlType -or $node.Current.ControlType -eq $ControlType
        if (-not ($nameMatches -and $typeMatches)) {
            continue
        }
        $withinScope = $true
        if ($null -ne $scopeBounds) {
            try {
                $nodeBounds = $node.Current.BoundingRectangle
                $withinScope =
                    $nodeBounds -is [System.Windows.Rect] -and
                    $nodeBounds.Width -gt 0 -and
                    $nodeBounds.Height -gt 0 -and
                    $nodeBounds.Left -ge $scopeBounds.Left -and
                    $nodeBounds.Top -ge $scopeBounds.Top -and
                    $nodeBounds.Right -le $scopeBounds.Right -and
                    $nodeBounds.Bottom -le $scopeBounds.Bottom
            }
            catch [System.Windows.Automation.ElementNotAvailableException] {
                $withinScope = $false
            }
        }
        if ($withinScope) {
            return $node
        }
    }
    return $null
}

function Wait-ForElement {
    param(
        [Parameter(Mandatory)]
        [string]$Name,
        [System.Windows.Automation.ControlType]$ControlType,
        [switch]$Prefix,
        [System.Windows.Automation.AutomationElement]$Root
    )

    return Wait-ForResult -Description "accessible element '$Name'" -Probe {
        Get-Element -Name $Name -ControlType $ControlType -Prefix:$Prefix -Root $Root
    }
}

function Wait-ForElementAbsent {
    param(
        [Parameter(Mandatory)]
        [string]$Name,
        [System.Windows.Automation.ControlType]$ControlType,
        [switch]$Prefix,
        [System.Windows.Automation.AutomationElement]$Root
    )

    return Wait-ForResult -Description "accessible element '$Name' to disappear" -Probe {
        $element = Get-Element -Name $Name -ControlType $ControlType -Prefix:$Prefix -Root $Root
        if ($null -eq $element) {
            return [IntPtr]1
        }
        return $null
    }
}

function Activate-Element {
    param(
        [Parameter(Mandatory)]
        [System.Windows.Automation.AutomationElement]$Element
    )

    $rawPattern = $null
    if ($Element.TryGetCurrentPattern(
        [System.Windows.Automation.InvokePattern]::Pattern,
        [ref]$rawPattern
    )) {
        $pattern = [System.Windows.Automation.InvokePattern]$rawPattern
        $pattern.Invoke()
        return
    }
    if ($Element.TryGetCurrentPattern(
        [System.Windows.Automation.ExpandCollapsePattern]::Pattern,
        [ref]$rawPattern
    )) {
        $pattern = [System.Windows.Automation.ExpandCollapsePattern]$rawPattern
        if (
            $pattern.Current.ExpandCollapseState -ne
            [System.Windows.Automation.ExpandCollapseState]::Expanded
        ) {
            $pattern.Expand()
        }
        return
    }
    if ($Element.TryGetCurrentPattern(
        [System.Windows.Automation.TogglePattern]::Pattern,
        [ref]$rawPattern
    )) {
        $pattern = [System.Windows.Automation.TogglePattern]$rawPattern
        $pattern.Toggle()
        return
    }
    $supported = $Element.GetSupportedPatterns() | ForEach-Object { $_.ProgrammaticName }
    throw (
        "accessible '$($Element.Current.Name)' cannot be activated; supported patterns: " +
        ($supported -join ", ")
    )
}

function Try-ExpandSubmenuElement {
    param(
        [Parameter(Mandatory)]
        [System.Windows.Automation.AutomationElement]$Element
    )

    $rawPattern = $null
    if (-not $Element.TryGetCurrentPattern(
        [System.Windows.Automation.ExpandCollapsePattern]::Pattern,
        [ref]$rawPattern
    )) {
        return $false
    }
    $pattern = [System.Windows.Automation.ExpandCollapsePattern]$rawPattern
    if (
        $pattern.Current.ExpandCollapseState -eq
        [System.Windows.Automation.ExpandCollapseState]::Expanded
    ) {
        return $true
    }
    $pattern.Expand()
    return $true
}

function Test-ViewMenuOpen {
    $null -ne (Get-Element -Name "Fit Image to View" -Prefix -ControlType (
        [System.Windows.Automation.ControlType]::Button
    ))
}

function Open-ViewMenuIfNeeded {
    if (Test-ViewMenuOpen) {
        return
    }
    $view = Get-Element -Name "View" -ControlType (
        [System.Windows.Automation.ControlType]::Button
    )
    if ($null -eq $view) {
        $view = Wait-ForElement -Name "View" -ControlType (
            [System.Windows.Automation.ControlType]::Button
        )
    }
    Activate-Element -Element $view
    Wait-ForResult -Description "the open View menu" -Probe {
        if (Test-ViewMenuOpen) {
            return [IntPtr]1
        }
        return $null
    } | Out-Null
}

function Invoke-ElementClick {
    param(
        [Parameter(Mandatory)]
        [System.Windows.Automation.AutomationElement]$Element
    )

    try {
        $bounds = $Element.Current.BoundingRectangle
        if ($bounds.Width -le 0 -or $bounds.Height -le 0) {
            return $false
        }
        $x = [int][Math]::Floor($bounds.Left + ($bounds.Width / 2.0))
        $y = [int][Math]::Floor($bounds.Top + ($bounds.Height / 2.0))
        return [ViewrAccessibilityNativeMethods]::ClickScreenPoint(
            $script:Window,
            $x,
            $y
        )
    }
    catch {
        return $false
    }
}

function Expand-NestedMenuItem {
    param(
        [Parameter(Mandatory)]
        [System.Windows.Automation.AutomationElement]$Element
    )

    # Nested AccessKit menu rows often stay collapsed after Invoke alone.
    # Prefer ExpandCollapse, then a real pointer click on the row, then Invoke,
    # then Right Arrow only when the provider accepts focus on the nested row.
    [void](Try-ExpandSubmenuElement -Element $Element)
    if (-not (Invoke-ElementClick -Element $Element)) {
        try {
            Activate-Element -Element $Element
        }
        catch {
            # Fall through to keyboard expansion below.
        }
    }
    $fresh = $Element
    try {
        $name = [string]$Element.Current.Name
        if (-not [string]::IsNullOrWhiteSpace($name)) {
            $resolved = Get-Element -Name $name -ControlType (
                [System.Windows.Automation.ControlType]::Button
            )
            if ($null -ne $resolved) {
                $fresh = $resolved
                [void](Try-ExpandSubmenuElement -Element $fresh)
            }
        }
    }
    catch [System.Windows.Automation.ElementNotAvailableException] {
        # Tree refreshed; keyboard path still has a chance.
    }
    Send-ApplicationKey `
        -VirtualKey 0x27 `
        -PreferredFocusElement $fresh `
        -RequirePreferredFocus
}

function Get-ToggleState {
    param(
        [Parameter(Mandatory)]
        [System.Windows.Automation.AutomationElement]$Element
    )

    $pattern = [System.Windows.Automation.TogglePattern]$Element.GetCurrentPattern(
        [System.Windows.Automation.TogglePattern]::Pattern
    )
    return $pattern.Current.ToggleState
}

function Toggle-Element {
    param(
        [Parameter(Mandatory)]
        [System.Windows.Automation.AutomationElement]$Element
    )

    $pattern = [System.Windows.Automation.TogglePattern]$Element.GetCurrentPattern(
        [System.Windows.Automation.TogglePattern]::Pattern
    )
    $pattern.Toggle()
}

function Wait-ForToggleState {
    param(
        [Parameter(Mandatory)]
        [string]$Name,
        [Parameter(Mandatory)]
        [System.Windows.Automation.ToggleState]$State
    )

    return Wait-ForResult -Description "'$Name' toggle state $State" -Probe {
        $element = Get-Element -Name $Name
        if ($null -eq $element) {
            return $null
        }
        $rawPattern = $null
        if (-not $element.TryGetCurrentPattern(
            [System.Windows.Automation.TogglePattern]::Pattern,
            [ref]$rawPattern
        )) {
            return $null
        }
        $pattern = [System.Windows.Automation.TogglePattern]$rawPattern
        if ($pattern.Current.ToggleState -eq $State) {
            return $element
        }
        return $null
    }
}

function Get-SelectionState {
    param(
        [Parameter(Mandatory)]
        [System.Windows.Automation.AutomationElement]$Element
    )

    $pattern = [System.Windows.Automation.SelectionItemPattern]$Element.GetCurrentPattern(
        [System.Windows.Automation.SelectionItemPattern]::Pattern
    )
    return $pattern.Current.IsSelected
}

function Select-Element {
    param(
        [Parameter(Mandatory)]
        [System.Windows.Automation.AutomationElement]$Element
    )

    $pattern = [System.Windows.Automation.SelectionItemPattern]$Element.GetCurrentPattern(
        [System.Windows.Automation.SelectionItemPattern]::Pattern
    )
    $pattern.Select()
}

function Wait-ForSelectionState {
    param(
        [Parameter(Mandatory)]
        [string]$Name,
        [Parameter(Mandatory)]
        [bool]$Selected,
        [switch]$Prefix,
        [System.Windows.Automation.ControlType]$ControlType = (
            [System.Windows.Automation.ControlType]::RadioButton
        )
    )

    return Wait-ForResult -Description "'$Name' selected state $Selected" -Probe {
        $element = Get-Element -Name $Name -Prefix:$Prefix -ControlType $ControlType
        if ($null -ne $element -and (Get-SelectionState -Element $element) -eq $Selected) {
            return $element
        }
        return $null
    }
}

function Open-ViewSubmenu {
    param(
        [Parameter(Mandatory)]
        [string]$Name,
        [Parameter(Mandatory)]
        [string]$ExpectedChildName,
        [System.Windows.Automation.ControlType]$ExpectedChildControlType,
        [switch]$ExpectedChildPrefix
    )

    for ($attempt = 1; $attempt -le 5; $attempt++) {
        $child = Get-Element `
            -Name $ExpectedChildName `
            -Prefix:$ExpectedChildPrefix `
            -ControlType $ExpectedChildControlType
        if ($null -ne $child) {
            return
        }

        # Do not toggle View when it is already open. A second Invoke closes it
        # and races the nested row publication on CI runners.
        Open-ViewMenuIfNeeded
        $submenu = Get-Element -Name $Name -Prefix -ControlType (
            [System.Windows.Automation.ControlType]::Button
        )
        if ($null -eq $submenu) {
            Open-ViewMenuIfNeeded
            $submenu = Wait-ForElement -Name $Name -Prefix -ControlType (
                [System.Windows.Automation.ControlType]::Button
            )
        }
        Expand-NestedMenuItem -Element $submenu

        $publishDeadline = [DateTime]::UtcNow.AddSeconds(5)
        $nextExpandAt = [DateTime]::UtcNow.AddMilliseconds(400)
        $expandFallbackCount = 1
        while ([DateTime]::UtcNow -lt $publishDeadline) {
            if ($script:Process.HasExited) {
                throw "viewr exited while opening the '$Name' submenu"
            }
            try {
                $child = Get-Element `
                    -Name $ExpectedChildName `
                    -Prefix:$ExpectedChildPrefix `
                    -ControlType $ExpectedChildControlType
                if ($null -ne $child) {
                    return
                }

                if (
                    $expandFallbackCount -lt 5 -and
                    [DateTime]::UtcNow -ge $nextExpandAt
                ) {
                    if (-not (Test-ViewMenuOpen)) {
                        Open-ViewMenuIfNeeded
                    }
                    $preferredFocusElement = Get-Element -Name $Name -Prefix -ControlType (
                        [System.Windows.Automation.ControlType]::Button
                    )
                    if ($null -ne $preferredFocusElement) {
                        Expand-NestedMenuItem -Element $preferredFocusElement
                    }
                    $expandFallbackCount += 1
                    $nextExpandAt = [DateTime]::UtcNow.AddMilliseconds(500)
                }
            }
            catch [System.Windows.Automation.ElementNotAvailableException] {
                # Retry from the current tree after an accessibility refresh.
            }
            Start-Sleep -Milliseconds 80
        }

        if ($attempt -lt 5) {
            # Escape dismisses open menus. Switching through File resets View so
            # the next attempt starts from a known closed nested-menu state.
            Send-ApplicationKey -VirtualKey 0x1B
            Start-Sleep -Milliseconds 120
            Send-ApplicationKey -VirtualKey 0x1B
            Start-Sleep -Milliseconds 100
            Wait-ForResult -Description "the File menu action before retrying '$Name'" -Probe {
                $file = Get-Element -Name "File" -ControlType (
                    [System.Windows.Automation.ControlType]::Button
                )
                if ($null -eq $file) {
                    return $null
                }
                Activate-Element -Element $file
                return [IntPtr]1
            } | Out-Null
            Wait-ForElementAbsent -Name $Name -Prefix -ControlType (
                [System.Windows.Automation.ControlType]::Button
            ) | Out-Null
        }
    }

    $treeSummary = Get-TreeSummary
    throw (
        "submenu '$Name' did not expose '$ExpectedChildName' after five attempts; " +
        "accessible tree: $treeSummary"
    )
}

function Test-EditMenuOpen {
    # Crop is a stable top-level Edit action published only while Edit is open.
    $null -ne (Get-Element -Name "Crop" -Prefix -ControlType (
        [System.Windows.Automation.ControlType]::Button
    ))
}

function Open-EditMenuIfNeeded {
    if (Test-EditMenuOpen) {
        return
    }
    $edit = Get-Element -Name "Edit" -ControlType (
        [System.Windows.Automation.ControlType]::Button
    )
    if ($null -eq $edit) {
        $edit = Wait-ForElement -Name "Edit" -ControlType (
            [System.Windows.Automation.ControlType]::Button
        )
    }
    Activate-Element -Element $edit
    Wait-ForResult -Description "the open Edit menu" -Probe {
        if (Test-EditMenuOpen) {
            return [IntPtr]1
        }
        return $null
    } | Out-Null
}

function Open-EditSubmenu {
    param(
        [Parameter(Mandatory)]
        [string]$Name,
        [Parameter(Mandatory)]
        [string]$ExpectedChildName,
        [System.Windows.Automation.ControlType]$ExpectedChildControlType = (
            [System.Windows.Automation.ControlType]::RadioButton
        ),
        [switch]$ExpectedChildPrefix
    )

    for ($attempt = 1; $attempt -le 5; $attempt++) {
        $child = Get-Element `
            -Name $ExpectedChildName `
            -Prefix:$ExpectedChildPrefix `
            -ControlType $ExpectedChildControlType
        if ($null -ne $child) {
            return
        }

        Open-EditMenuIfNeeded
        $submenu = Get-Element -Name $Name -Prefix -ControlType (
            [System.Windows.Automation.ControlType]::Button
        )
        if ($null -eq $submenu) {
            Open-EditMenuIfNeeded
            $submenu = Wait-ForElement -Name $Name -Prefix -ControlType (
                [System.Windows.Automation.ControlType]::Button
            )
        }
        Expand-NestedMenuItem -Element $submenu

        $publishDeadline = [DateTime]::UtcNow.AddSeconds(5)
        $nextExpandAt = [DateTime]::UtcNow.AddMilliseconds(400)
        $expandFallbackCount = 1
        while ([DateTime]::UtcNow -lt $publishDeadline) {
            if ($script:Process.HasExited) {
                throw "viewr exited while opening the Edit '$Name' submenu"
            }
            try {
                $child = Get-Element `
                    -Name $ExpectedChildName `
                    -Prefix:$ExpectedChildPrefix `
                    -ControlType $ExpectedChildControlType
                if ($null -ne $child) {
                    return
                }

                if (
                    $expandFallbackCount -lt 5 -and
                    [DateTime]::UtcNow -ge $nextExpandAt
                ) {
                    if (-not (Test-EditMenuOpen)) {
                        Open-EditMenuIfNeeded
                    }
                    $preferredFocusElement = Get-Element -Name $Name -Prefix -ControlType (
                        [System.Windows.Automation.ControlType]::Button
                    )
                    if ($null -ne $preferredFocusElement) {
                        Expand-NestedMenuItem -Element $preferredFocusElement
                    }
                    $expandFallbackCount += 1
                    $nextExpandAt = [DateTime]::UtcNow.AddMilliseconds(500)
                }
            }
            catch [System.Windows.Automation.ElementNotAvailableException] {
                # Retry from the current tree after an accessibility refresh.
            }
            Start-Sleep -Milliseconds 80
        }

        if ($attempt -lt 5) {
            Send-ApplicationKey -VirtualKey 0x1B
            Start-Sleep -Milliseconds 120
            Send-ApplicationKey -VirtualKey 0x1B
            Start-Sleep -Milliseconds 100
            Wait-ForResult -Description "the File menu action before retrying Edit '$Name'" -Probe {
                $file = Get-Element -Name "File" -ControlType (
                    [System.Windows.Automation.ControlType]::Button
                )
                if ($null -eq $file) {
                    return $null
                }
                Activate-Element -Element $file
                return [IntPtr]1
            } | Out-Null
            Wait-ForElementAbsent -Name $Name -Prefix -ControlType (
                [System.Windows.Automation.ControlType]::Button
            ) | Out-Null
        }
    }

    $treeSummary = Get-TreeSummary
    throw (
        "Edit submenu '$Name' did not expose '$ExpectedChildName' after five attempts; " +
        "accessible tree: $treeSummary"
    )
}

function Set-ApplicationFocusHint {
    param(
        [Parameter(Mandatory)]
        [System.Windows.Automation.AutomationElement]$Element
    )

    # Focus here is advisory, so a provider that refuses it is not a result.
    # UIA focusability, element locality, and element availability can each
    # change between discovery and SetFocus, and the refusals arrive as
    # different exception types: catching one of them left the others fatal.
    # The gate is native key delivery below plus the semantic effect every
    # caller asserts, so a hint that does not apply cannot hide a defect: a key
    # that fails to land still fails those checks. Report the refusal so a
    # later failure carries its context, then continue.
    try {
        $Element.SetFocus()
        return $true
    }
    catch {
        Write-Host "accessibility-smoke: focus hint not applied: $($_.Exception.Message)"
        return $false
    }
}

function Send-ApplicationKey {
    param(
        [Parameter(Mandatory)]
        [ValidateRange(1, 255)]
        [int]$VirtualKey,
        [System.Windows.Automation.AutomationElement]$PreferredFocusElement,
        [switch]$RequirePreferredFocus
    )

    $applicationRoot = [System.Windows.Automation.AutomationElement]::FromHandle(
        $script:Window
    )
    [void](Set-ApplicationFocusHint -Element $applicationRoot)
    if ($null -ne $PreferredFocusElement) {
        $preferredFocusApplied = Set-ApplicationFocusHint -Element $PreferredFocusElement
        if ($RequirePreferredFocus -and -not $preferredFocusApplied) {
            return
        }
    }
    Start-Sleep -Milliseconds 50
    if (-not [ViewrAccessibilityNativeMethods]::SendKeyPress(
        $script:Window,
        [uint16]$VirtualKey
    )) {
        throw "failed to deliver focused keyboard input for virtual key $VirtualKey"
    }
}

function Stop-TestApplication {
    if ($null -eq $script:Process -or $script:Process.HasExited) {
        $script:Process = $null
        $script:Window = [IntPtr]::Zero
        return
    }
    if (
        $script:Window -ne [IntPtr]::Zero -and
        [ViewrAccessibilityNativeMethods]::WindowBelongsToProcess(
            $script:Window,
            [uint32]$script:Process.Id
        )
    ) {
        [void][ViewrAccessibilityNativeMethods]::PostMessage(
            $script:Window,
            0x0010,
            [IntPtr]::Zero,
            [IntPtr]::Zero
        )
    }
    if (-not $script:Process.WaitForExit(3000)) {
        $script:Process.Kill($true)
        $script:Process.WaitForExit()
    }
    $script:Process.Dispose()
    $script:Process = $null
    $script:Window = [IntPtr]::Zero
}

function Start-TestApplication {
    param([string]$ImagePath)

    $startInfo = [Diagnostics.ProcessStartInfo]::new()
    $startInfo.FileName = $binaryPath
    $startInfo.UseShellExecute = $false
    if (-not [string]::IsNullOrWhiteSpace($ImagePath)) {
        $startInfo.ArgumentList.Add($ImagePath)
    }
    $startInfo.Environment["APPDATA"] = $testDirectory
    $script:Process = [Diagnostics.Process]::Start($startInfo)
    if ($null -eq $script:Process) {
        throw "viewr process did not start"
    }
    $script:Window = Wait-ForResult -Description "the visible viewr window" -Probe {
        Get-ApplicationWindow
    }
}

$binaryPath = (Resolve-Path -LiteralPath $Binary).Path
$defaultGExiv2Python = "C:\Program Files\GIMP 3\bin\python.exe"
$gexiv2PythonPath = if (-not [string]::IsNullOrWhiteSpace($GExiv2Python)) {
    $resolved = Resolve-Path -LiteralPath $GExiv2Python -ErrorAction Stop
    if (-not [IO.File]::Exists($resolved.Path)) {
        throw "GExiv2Python must name an existing Python executable"
    }
    $resolved.Path
}
elseif ([IO.File]::Exists($defaultGExiv2Python)) {
    $defaultGExiv2Python
}
else {
    $null
}
$gexiv2Status = "skipped because no compatible Python was supplied or found in GIMP 3"
$versionMatch = [regex]::Match(
    (& $binaryPath --version | Out-String).Trim(),
    '^viewr (?<Version>\S+)$'
)
if (-not $versionMatch.Success) {
    throw "viewr --version did not return the expected local version contract"
}
$currentVersionText = "Current version: $($versionMatch.Groups['Version'].Value)"
$testDirectory = Join-Path (
    [IO.Path]::GetFullPath((Join-Path (Get-Location) "target"))
) "accessibility-smoke-$PID-$([Guid]::NewGuid().ToString('N'))"
$firstImage = Join-Path $testDirectory "first.png"
$secondImage = Join-Path $testDirectory "second.png"
$ratedImage = Join-Path $testDirectory "rated.jpg"
$collageDirectory = Join-Path $testDirectory "collage"
$cullDirectory = Join-Path $testDirectory "cull"
$navigationDirectory = Join-Path $testDirectory "navigation"
$appearanceDirectory = Join-Path $testDirectory "viewr"
$appearanceFile = Join-Path $appearanceDirectory "appearance"
$folderSortFile = Join-Path $appearanceDirectory "folder-sort"
$png = [Convert]::FromBase64String(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="
)

$script:Process = $null
$script:Window = [IntPtr]::Zero

try {
    [IO.Directory]::CreateDirectory($testDirectory) | Out-Null
    [IO.File]::WriteAllBytes($firstImage, $png)
    [IO.File]::WriteAllBytes($secondImage, $png)
    [IO.File]::SetLastWriteTimeUtc($firstImage, [DateTime]::UtcNow.AddMinutes(-2))
    [IO.File]::SetLastWriteTimeUtc($secondImage, [DateTime]::UtcNow)

    Start-TestApplication

    $root = Wait-ForResult -Description "the native AccessKit tree" -Probe {
        $candidate = [System.Windows.Automation.AutomationElement]::FromHandle($script:Window)
        if (
            $candidate.Current.Name -eq "viewr" -and
            $candidate.Current.ControlType -eq [System.Windows.Automation.ControlType]::Window
        ) {
            return $candidate
        }
        return $null
    }
    if (-not $root.Current.IsKeyboardFocusable) {
        throw "the native accessibility root is not keyboard-focusable"
    }
    $emptyWindowClientSize = Get-ApplicationClientSize

    foreach ($menu in @("File", "Edit", "Tools", "View", "Help")) {
        $element = Wait-ForElement -Name $menu -ControlType (
            [System.Windows.Automation.ControlType]::Button
        )
        if (-not $element.Current.IsKeyboardFocusable) {
            throw "the '$menu' menu is not keyboard-focusable"
        }
    }
    Wait-ForElement `
        -Name "Open File, Open Folder, or drop a file or folder. A dropped file also browses its folder when access allows. Open Folder selects the folder for this session." `
        -ControlType ([System.Windows.Automation.ControlType]::Text) | Out-Null
    Wait-ForElement -Name "Open File" -ControlType (
        [System.Windows.Automation.ControlType]::Button
    ) | Out-Null
    Wait-ForElement -Name "Open Folder" -ControlType (
        [System.Windows.Automation.ControlType]::Button
    ) | Out-Null
    Wait-ForElement -Name "Local only. No cloud or viewr activity log." -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null

    Stop-TestApplication
    Start-TestApplication -ImagePath $firstImage

    $fileMenu = Wait-ForElement -Name "File" -ControlType (
        [System.Windows.Automation.ControlType]::Button
    )
    Activate-Element -Element $fileMenu
    $undoTrash = Wait-ForElement -Name "Undo Trash" -Prefix -ControlType (
        [System.Windows.Automation.ControlType]::Button
    )
    if ($undoTrash.Current.Name -ne "Undo Trash") {
        throw "Undo Trash exposed a receipt count before a recoverable action existed"
    }
    if ($undoTrash.Current.IsEnabled) {
        throw "Undo Trash was enabled without a recoverable trash receipt"
    }
    $moveToTrash = Wait-ForElement -Name "Move to Trash" -Prefix -ControlType (
        [System.Windows.Automation.ControlType]::Button
    )
    if (-not $moveToTrash.Current.IsEnabled) {
        throw "Move to Trash was disabled for a loaded image"
    }
    foreach ($obsoleteCullingAction in @(
        "Mark for batch trash",
        "Review next marked image",
        "Move 1 marked image",
        "Remove batch-trash mark"
    )) {
        Wait-ForElementAbsent `
            -Name $obsoleteCullingAction `
            -Prefix `
            -ControlType ([System.Windows.Automation.ControlType]::Button) | Out-Null
    }
    Send-ApplicationKey -VirtualKey 0x1B
    Wait-ForElement -Name "first.png" -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null
    # The GPU canvas is exposed as an image named by the presented file.
    Wait-ForElement -Name "first.png" -ControlType (
        [System.Windows.Automation.ControlType]::Image
    ) | Out-Null
    Wait-ForElement -Name "1 × 1" -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null
    $imageWindowClientSize = Get-ApplicationClientSize
    if (
        $imageWindowClientSize.Width -ne $emptyWindowClientSize.Width -or
        $imageWindowClientSize.Height -ne $emptyWindowClientSize.Height
    ) {
        throw (
            "opening the initial image resized the client area from " +
            "$($emptyWindowClientSize.Width)x$($emptyWindowClientSize.Height) to " +
            "$($imageWindowClientSize.Width)x$($imageWindowClientSize.Height)"
        )
    }
    Wait-ForElement -Name "2 / 2" -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null

    $fileMenu = Wait-ForElement -Name "File" -ControlType (
        [System.Windows.Automation.ControlType]::Button
    )
    Activate-Element -Element $fileMenu
    $preferences = Wait-ForElement -Name "Preferences..." -ControlType (
        [System.Windows.Automation.ControlType]::Button
    )
    Activate-Element -Element $preferences
    $preferencesModal = Wait-ForElement -Name "Preferences." -Prefix -ControlType (
        [System.Windows.Automation.ControlType]::Window
    )
    Wait-ForSelectionState -Name "Latest First" -Selected $true | Out-Null
    $nameSort = Wait-ForSelectionState -Name "Name" -Selected $false
    Select-Element -Element $nameSort
    Wait-ForSelectionState -Name "Name" -Selected $true | Out-Null
    if (-not [IO.File]::Exists($folderSortFile)) {
        throw "selecting Name did not persist the isolated folder-sort preference"
    }
    $folderSortValue = [IO.File]::ReadAllText($folderSortFile)
    if (-not [string]::Equals($folderSortValue, "name`n", [StringComparison]::Ordinal)) {
        throw "folder-sort preference file did not contain the exact validated value"
    }
    $associationGuide = Wait-ForElement `
        -Name "Open Default Image Viewer Guide..." `
        -Root $preferencesModal `
        -ControlType ([System.Windows.Automation.ControlType]::Button)
    Activate-Element -Element $associationGuide
    $associationModal = Wait-ForElement -Name "Default image viewer." -Prefix -ControlType (
        [System.Windows.Automation.ControlType]::Window
    )
    Wait-ForElement `
        -Name "Open Windows Default Apps" `
        -Root $associationModal `
        -ControlType ([System.Windows.Automation.ControlType]::Button) | Out-Null
    $closeAssociations = Wait-ForElement `
        -Name "Close" `
        -Root $associationModal `
        -ControlType ([System.Windows.Automation.ControlType]::Button)
    Activate-Element -Element $closeAssociations
    Wait-ForElementAbsent -Name "Default image viewer." -Prefix -ControlType (
        [System.Windows.Automation.ControlType]::Window
    ) | Out-Null
    Wait-ForElement -Name "1 / 2" -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null

    $help = Wait-ForElement -Name "Help" -ControlType (
        [System.Windows.Automation.ControlType]::Button
    )
    Activate-Element -Element $help
    $updateViewr = Wait-ForElement -Name "Get latest release..." -ControlType (
        [System.Windows.Automation.ControlType]::Button
    )
    Activate-Element -Element $updateViewr
    $updateModal = Wait-ForElement -Name "Update viewr." -Prefix -ControlType (
        [System.Windows.Automation.ControlType]::Window
    )
    foreach ($updateText in @(
        $currentVersionText,
        "viewr never checks for or downloads updates by itself.",
        "Updates are explicit and come from the official GitHub release.",
        "Open the latest stable release in your browser, review its version and checksums, then close viewr before installing it.",
        "This hands off only the release URL to your default browser. viewr itself does not connect to GitHub or run an updater."
    )) {
        Wait-ForElement -Name $updateText -Root $updateModal -ControlType (
            [System.Windows.Automation.ControlType]::Text
        ) | Out-Null
    }
    Wait-ForElement -Name "Get latest release" -Root $updateModal -ControlType (
        [System.Windows.Automation.ControlType]::Button
    ) | Out-Null
    $closeUpdate = Wait-ForElement -Name "Close" -Root $updateModal -ControlType (
        [System.Windows.Automation.ControlType]::Button
    )
    Activate-Element -Element $closeUpdate
    Wait-ForElementAbsent -Name "Update viewr." -Prefix -ControlType (
        [System.Windows.Automation.ControlType]::Window
    ) | Out-Null

    $help = Wait-ForElement -Name "Help" -ControlType (
        [System.Windows.Automation.ControlType]::Button
    )
    Activate-Element -Element $help
    $about = Wait-ForElement -Name "About viewr" -ControlType (
        [System.Windows.Automation.ControlType]::Button
    )
    Activate-Element -Element $about
    $aboutModal = Wait-ForElement -Name "About viewr" -Prefix -ControlType (
        [System.Windows.Automation.ControlType]::Window
    )
    foreach ($aboutText in @(
        "Space  Fit",
        "[ / ]",
        "F5  Reload file",
        "T G I"
    )) {
        Wait-ForResult -Description "visible About shortcut '$aboutText'" -Probe {
            $element = Get-Element -Name $aboutText -Prefix -Root $aboutModal -ControlType (
                [System.Windows.Automation.ControlType]::Text
            )
            if ($null -ne $element) { return $element }
            # Font metrics and available height can put later groups below the
            # viewport. Use the viewer's real scroll interaction, then require
            # the expected text to be fully within the modal's bounds.
            $bounds = $aboutModal.Current.BoundingRectangle
            $x = [int]($bounds.Left + $bounds.Width / 2)
            $y = [int]($bounds.Top + $bounds.Height / 2)
            if (-not [ViewrAccessibilityNativeMethods]::ScrollScreenPoint(
                $script:Window, $x, $y, -120
            )) { throw 'the About scroll input was not delivered' }
            return $null
        } | Out-Null
    }
    $closeAbout = Wait-ForElement -Name "Close" -Root $aboutModal -ControlType (
        [System.Windows.Automation.ControlType]::Button
    )
    Activate-Element -Element $closeAbout
    Wait-ForElementAbsent -Name "About viewr" -Prefix -ControlType (
        [System.Windows.Automation.ControlType]::Window
    ) | Out-Null

    Open-ViewSubmenu `
        -Name "Appearance: System" `
        -ExpectedChildName "System:" `
        -ExpectedChildPrefix `
        -ExpectedChildControlType ([System.Windows.Automation.ControlType]::RadioButton)
    Wait-ForElement `
        -Name "Changes app chrome and its default canvas. Image pixels stay unchanged; Image Background overrides the canvas separately." `
        -ControlType ([System.Windows.Automation.ControlType]::Text) | Out-Null
    Wait-ForSelectionState -Name "System:" -Prefix -Selected $true | Out-Null
    $lightTheme = Wait-ForSelectionState -Name "Light:" -Prefix -Selected $false
    Select-Element -Element $lightTheme
    Open-ViewSubmenu `
        -Name "Appearance: Light" `
        -ExpectedChildName "System:" `
        -ExpectedChildPrefix `
        -ExpectedChildControlType ([System.Windows.Automation.ControlType]::RadioButton)
    Wait-ForSelectionState -Name "Light:" -Prefix -Selected $true | Out-Null
    $darkTheme = Wait-ForSelectionState -Name "Dark:" -Prefix -Selected $false
    Select-Element -Element $darkTheme
    Open-ViewSubmenu `
        -Name "Appearance: Dark" `
        -ExpectedChildName "System:" `
        -ExpectedChildPrefix `
        -ExpectedChildControlType ([System.Windows.Automation.ControlType]::RadioButton)
    Wait-ForSelectionState -Name "Dark:" -Prefix -Selected $true | Out-Null
    $consoleTheme = Wait-ForSelectionState -Name "Console:" -Prefix -Selected $false
    Select-Element -Element $consoleTheme
    Open-ViewSubmenu `
        -Name "Appearance: Console" `
        -ExpectedChildName "System:" `
        -ExpectedChildPrefix `
        -ExpectedChildControlType ([System.Windows.Automation.ControlType]::RadioButton)
    Wait-ForSelectionState -Name "Console:" -Prefix -Selected $true | Out-Null
    $systemTheme = Wait-ForSelectionState -Name "System:" -Prefix -Selected $false
    Select-Element -Element $systemTheme
    Open-ViewSubmenu `
        -Name "Appearance: System" `
        -ExpectedChildName "System:" `
        -ExpectedChildPrefix `
        -ExpectedChildControlType ([System.Windows.Automation.ControlType]::RadioButton)
    Wait-ForSelectionState `
        -Name "System: Follows your operating system. Currently " `
        -Prefix `
        -Selected $true | Out-Null
    $consoleTheme = Wait-ForSelectionState -Name "Console:" -Prefix -Selected $false
    Select-Element -Element $consoleTheme
    Open-ViewSubmenu `
        -Name "Appearance: Console" `
        -ExpectedChildName "System:" `
        -ExpectedChildPrefix `
        -ExpectedChildControlType ([System.Windows.Automation.ControlType]::RadioButton)
    Wait-ForSelectionState -Name "Console:" -Prefix -Selected $true | Out-Null
    if (-not [IO.File]::Exists($appearanceFile)) {
        throw "selecting Console did not persist the isolated appearance preference"
    }
    $appearanceValue = [IO.File]::ReadAllText($appearanceFile)
    if (-not [string]::Equals($appearanceValue, "console`n", [StringComparison]::Ordinal)) {
        throw "Console preference file did not contain the exact validated value"
    }

    Stop-TestApplication
    Start-TestApplication -ImagePath $firstImage
    Wait-ForElement -Name "first.png" -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null
    Open-ViewSubmenu `
        -Name "Appearance: Console" `
        -ExpectedChildName "System:" `
        -ExpectedChildPrefix `
        -ExpectedChildControlType ([System.Windows.Automation.ControlType]::RadioButton)
    Wait-ForSelectionState -Name "Console:" -Prefix -Selected $true | Out-Null
    $fileMenu = Wait-ForElement -Name "File" -ControlType (
        [System.Windows.Automation.ControlType]::Button
    )
    Activate-Element -Element $fileMenu
    $openWith = Wait-ForElement -Name "Open With..." -ControlType (
        [System.Windows.Automation.ControlType]::Button
    )
    if (-not $openWith.Current.IsEnabled) {
        throw "Open With was not enabled for the accepted current image"
    }

    Open-ViewSubmenu -Name "Panels" -ExpectedChildName "Tools T"
    foreach ($panel in @("Tools T", "Folder Previews G", "Image Information I")) {
        Wait-ForToggleState -Name $panel -State (
            [System.Windows.Automation.ToggleState]::Off
        ) | Out-Null
    }

    $tools = Wait-ForToggleState -Name "Tools T" -State (
        [System.Windows.Automation.ToggleState]::Off
    )
    Toggle-Element -Element $tools
    $collapseTools = Wait-ForElement -Name "Collapse tools panel" -ControlType (
        [System.Windows.Automation.ControlType]::Button
    )
    $rotateClockwise = Wait-ForElement -Name "Rotate clockwise (R)" -ControlType (
        [System.Windows.Automation.ControlType]::Button
    )
    Activate-Element -Element $rotateClockwise
    $crop = Wait-ForElement -Name "Crop (C)" -ControlType (
        [System.Windows.Automation.ControlType]::Button
    )
    Activate-Element -Element $crop
    Wait-ForElement -Name "Cancel" -ControlType (
        [System.Windows.Automation.ControlType]::Button
    ) | Out-Null
    $replacedPng = [Convert]::FromBase64String(
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=="
    )
    [IO.File]::WriteAllBytes($firstImage, $replacedPng)
    Wait-ForElement -Name "Source may have changed. Press F5" -Prefix -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null
    Wait-ForElement -Name "first.png" -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null
    Send-ApplicationKey -VirtualKey 0x74
    Wait-ForElementAbsent `
        -Name "Source may have changed. Press F5" `
        -Prefix `
        -ControlType ([System.Windows.Automation.ControlType]::Text) | Out-Null
    Wait-ForElementAbsent `
        -Name "Mark for batch trash" `
        -Prefix `
        -ControlType ([System.Windows.Automation.ControlType]::Button) | Out-Null
    Wait-ForElementAbsent -Name "Cancel" -ControlType (
        [System.Windows.Automation.ControlType]::Button
    ) | Out-Null
    $editMenu = Wait-ForElement -Name "Edit" -ControlType (
        [System.Windows.Automation.ControlType]::Button
    )
    Activate-Element -Element $editMenu
    $startCrop = Wait-ForElement -Name "Crop" -Prefix -ControlType (
        [System.Windows.Automation.ControlType]::Button
    )
    Activate-Element -Element $startCrop
    $cancelCrop = Wait-ForElement -Name "Cancel" -ControlType (
        [System.Windows.Automation.ControlType]::Button
    )
    Activate-Element -Element $cancelCrop
    $spotHeal = Wait-ForElement -Name "Spot heal (J)" -ControlType (
        [System.Windows.Automation.ControlType]::Button
    )
    Activate-Element -Element $spotHeal
    Wait-ForElement -Name "Brush radius" -ControlType (
        [System.Windows.Automation.ControlType]::Slider
    ) | Out-Null
    Wait-ForElement -Name "Feather" -ControlType (
        [System.Windows.Automation.ControlType]::Slider
    ) | Out-Null
    Wait-ForElement -Name "Refresh source" -Prefix -ControlType (
        [System.Windows.Automation.ControlType]::Button
    ) | Out-Null
    $finishSpotHeal = Wait-ForElement -Name "Done Esc" -ControlType (
        [System.Windows.Automation.ControlType]::Button
    )
    Activate-Element -Element $finishSpotHeal
    Wait-ForElementAbsent -Name "Done Esc" -ControlType (
        [System.Windows.Automation.ControlType]::Button
    ) | Out-Null
    $collapseTools = Wait-ForElement -Name "Collapse tools panel" -ControlType (
        [System.Windows.Automation.ControlType]::Button
    )
    Activate-Element -Element $collapseTools
    Wait-ForElement -Name "Expand tools panel" -ControlType (
        [System.Windows.Automation.ControlType]::Button
    ) | Out-Null

    Open-ViewSubmenu -Name "Panels" -ExpectedChildName "Tools T"
    Wait-ForToggleState -Name "Tools T" -State (
        [System.Windows.Automation.ToggleState]::On
    ) | Out-Null
    $information = Wait-ForToggleState -Name "Image Information I" -State (
        [System.Windows.Automation.ToggleState]::Off
    )
    Toggle-Element -Element $information

    Wait-ForElement -Name "Source Privacy" -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null
    Wait-ForElement -Name "No supported EXIF detected." -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null
    Wait-ForElement `
        -Name "Limited EXIF scan. Other metadata or hidden pixel data may still exist." `
        -ControlType ([System.Windows.Automation.ControlType]::Text) | Out-Null

    $metadata = Wait-ForToggleState -Name "Keep camera metadata when saving" -State (
        [System.Windows.Automation.ToggleState]::Off
    )
    Toggle-Element -Element $metadata
    Wait-ForToggleState -Name "Keep camera metadata when saving" -State (
        [System.Windows.Automation.ToggleState]::On
    ) | Out-Null

    Open-ViewSubmenu `
        -Name "Panel Position" `
        -ExpectedChildName "Tools: Left" `
        -ExpectedChildControlType ([System.Windows.Automation.ControlType]::RadioButton)
    Wait-ForSelectionState -Name "Tools: Left" -Selected $true | Out-Null
    $toolsRight = Wait-ForSelectionState -Name "Tools: Right" -Selected $false
    Wait-ForSelectionState -Name "Image Information: Left" -Selected $false | Out-Null
    Wait-ForSelectionState -Name "Image Information: Right" -Selected $true | Out-Null
    Select-Element -Element $toolsRight

    Open-ViewSubmenu `
        -Name "Panel Position" `
        -ExpectedChildName "Tools: Left" `
        -ExpectedChildControlType ([System.Windows.Automation.ControlType]::RadioButton)
    Wait-ForSelectionState -Name "Tools: Right" -Selected $true | Out-Null
    $informationLeft = Wait-ForSelectionState `
        -Name "Image Information: Left" `
        -Selected $false
    Select-Element -Element $informationLeft

    Open-ViewSubmenu `
        -Name "Panel Position" `
        -ExpectedChildName "Tools: Left" `
        -ExpectedChildControlType ([System.Windows.Automation.ControlType]::RadioButton)
    Wait-ForSelectionState -Name "Image Information: Left" -Selected $true | Out-Null
    $view = Wait-ForElement -Name "View" -ControlType (
        [System.Windows.Automation.ControlType]::Button
    )
    Activate-Element -Element $view

    Open-ViewSubmenu -Name "Panels" -ExpectedChildName "Tools T"
    $previews = Wait-ForToggleState -Name "Folder Previews G" -State (
        [System.Windows.Automation.ToggleState]::Off
    )
    Toggle-Element -Element $previews
    Wait-ForElement -Name "Collapse folder previews" -ControlType (
        [System.Windows.Automation.ControlType]::Button
    ) | Out-Null
    # Folder previews are list items with native selected state, so a screen
    # reader hears which image is current rather than a pressed toggle.
    $listItem = [System.Windows.Automation.ControlType]::ListItem
    Wait-ForSelectionState -Name "image 1: first.png" -Selected $true -ControlType $listItem |
        Out-Null
    $secondThumbnail = Wait-ForSelectionState `
        -Name "image 2: second.png" `
        -Selected $false `
        -ControlType $listItem
    Select-Element -Element $secondThumbnail
    Wait-ForElement -Name "2 / 2" -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null
    Wait-ForSelectionState -Name "image 2: second.png" -Selected $true -ControlType $listItem |
        Out-Null
    Wait-ForSelectionState -Name "image 1: first.png" -Selected $false -ControlType $listItem |
        Out-Null

    Stop-TestApplication
    Add-Type -AssemblyName PresentationCore
    $pixels = [byte[]](255, 0, 0, 255)
    $bitmap = [System.Windows.Media.Imaging.BitmapSource]::Create(
        1,
        1,
        96,
        96,
        [System.Windows.Media.PixelFormats]::Bgra32,
        $null,
        $pixels,
        4
    )
    $encoder = [System.Windows.Media.Imaging.JpegBitmapEncoder]::new()
    $encoder.Frames.Add([System.Windows.Media.Imaging.BitmapFrame]::Create($bitmap))
    $ratedStream = [IO.File]::Create($ratedImage)
    try {
        $encoder.Save($ratedStream)
    }
    finally {
        $ratedStream.Dispose()
    }
    Start-TestApplication -ImagePath $ratedImage
    Wait-ForElement -Name "rated.jpg" -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null
    Wait-ForElement -Name "Rating: Unrated" -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null

    Open-EditSubmenu `
        -Name "Rating: Unrated" `
        -ExpectedChildName "Rating 4 of 5, shortcut 4" `
        -ExpectedChildControlType ([System.Windows.Automation.ControlType]::RadioButton)
    $ratingFour = Wait-ForSelectionState `
        -Name "Rating 4 of 5, shortcut 4" `
        -Selected $false
    Select-Element -Element $ratingFour
    $ratingModal = Wait-ForElement -Name "Save rating 4 of 5?" -Prefix -ControlType (
        [System.Windows.Automation.ControlType]::Window
    )
    if ($ratingModal.Current.Name -notlike "*File: rated.jpg.*") {
        throw "rating disclosure modal did not name the target file: $($ratingModal.Current.Name)"
    }
    $cancelRating = Wait-ForElement -Name "Cancel" -Root $ratingModal -ControlType (
        [System.Windows.Automation.ControlType]::Button
    )
    if (-not $cancelRating.Current.HasKeyboardFocus) {
        throw "the first rating-write disclosure did not focus its safe Cancel action"
    }
    $saveRating = Wait-ForElement -Name "Save rating" -Root $ratingModal -ControlType (
        [System.Windows.Automation.ControlType]::Button
    )
    Activate-Element -Element $saveRating
    Wait-ForElement -Name "Rating: 4 of 5" -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null

    Send-ApplicationKey -VirtualKey 0x35
    Wait-ForElement -Name "Rating: 5 of 5" -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null
    Send-ApplicationKey -VirtualKey 0x30
    Wait-ForElement -Name "Rating: Unrated" -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null
    Send-ApplicationKey -VirtualKey 0x34
    Wait-ForElement -Name "Rating: 4 of 5" -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null

    Open-ViewSubmenu `
        -Name "Rating Filter: All images" `
        -ExpectedChildName "All images" `
        -ExpectedChildControlType ([System.Windows.Automation.ControlType]::RadioButton)
    $ratingFourFilter = Wait-ForSelectionState `
        -Name "Rating filter: At least 4" `
        -Selected $false
    Select-Element -Element $ratingFourFilter
    Wait-ForElement -Name "1 / 1 rated 4+" -Prefix -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null
    Open-ViewSubmenu `
        -Name "Rating Filter: At least 4" `
        -ExpectedChildName "All images" `
        -ExpectedChildControlType ([System.Windows.Automation.ControlType]::RadioButton)
    Wait-ForSelectionState `
        -Name "Rating filter: At least 4" `
        -Selected $true | Out-Null
    Activate-Element -Element (Wait-ForElement -Name "View" -ControlType (
        [System.Windows.Automation.ControlType]::Button
    ))
    Wait-ForElement -Name "1 / 1 rated 4+" -Prefix -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null

    Open-ViewSubmenu `
        -Name "Rating Filter: At least 4" `
        -ExpectedChildName "All images" `
        -ExpectedChildControlType ([System.Windows.Automation.ControlType]::RadioButton)
    $ratingFiveFilter = Wait-ForSelectionState `
        -Name "Rating filter: At least 5" `
        -Selected $false
    Select-Element -Element $ratingFiveFilter
    Wait-ForElement -Name "No images are rated 5 or higher." -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null
    Send-ApplicationKey -VirtualKey 0x27
    Wait-ForElement -Name "Rating: 4 of 5" -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null

    Open-ViewSubmenu `
        -Name "Rating Filter: All images" `
        -ExpectedChildName "All images" `
        -ExpectedChildControlType ([System.Windows.Automation.ControlType]::RadioButton)
    $ratingFiveFilter = Wait-ForSelectionState `
        -Name "Rating filter: At least 5" `
        -Selected $false
    Select-Element -Element $ratingFiveFilter
    Wait-ForElement -Name "No images are rated 5 or higher." -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null
    $showAllRatings = Wait-ForElement -Name "Show all images" -ControlType (
        [System.Windows.Automation.ControlType]::Button
    )
    Activate-Element -Element $showAllRatings
    Wait-ForElement -Name "Rating: 4 of 5" -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null

    Stop-TestApplication
    $shell = New-Object -ComObject Shell.Application
    try {
        $folder = $shell.Namespace($testDirectory)
        $item = $folder.ParseName([IO.Path]::GetFileName($ratedImage))
        $simpleRating = $item.ExtendedProperty("System.SimpleRating")
        if ([int]$simpleRating -ne 4) {
            throw "Windows Shell Property System read System.SimpleRating '$simpleRating' instead of 4"
        }
    }
    finally {
        if ($null -ne $shell) {
            [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($shell)
        }
    }
    $streams = @(Get-Item -LiteralPath $ratedImage -Stream *)
    if ($streams.Count -ne 1 -or $streams[0].Stream -ne ':$DATA') {
        throw "rating persistence created an unexpected alternate data stream"
    }
    $unexpectedFiles = @(
        Get-ChildItem -LiteralPath $testDirectory -File |
            Where-Object { $_.Name -notin @("first.png", "second.png", "rated.jpg") }
    )
    if ($unexpectedFiles.Count -ne 0) {
        throw "rating persistence left an unexpected companion or transaction file"
    }
    if ($null -ne $gexiv2PythonPath) {
        $gexivOutput = & $gexiv2PythonPath -c (
            "import gi,sys; gi.require_version('GExiv2','0.10'); " +
            "from gi.repository import GExiv2; metadata=GExiv2.Metadata(); " +
            "metadata.open_path(sys.argv[1]); print(metadata.try_get_tag_string('Xmp.xmp.Rating'))"
        ) $ratedImage
        if ($LASTEXITCODE -ne 0 -or ($gexivOutput | Select-Object -Last 1) -ne "4") {
            throw "GExiv2 did not read Xmp.xmp.Rating as 4"
        }
        $gexiv2Status = "checked with $gexiv2PythonPath"
    }

    Start-TestApplication -ImagePath $ratedImage
    Wait-ForElement -Name "Rating: 4 of 5" -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null
    [IO.File]::Delete($ratedImage)
    Wait-ForElement -Name "This file is no longer at its selected path." -Prefix -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null
    Wait-ForElement -Name "rated.jpg" -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null

    Stop-TestApplication
    [IO.Directory]::CreateDirectory($collageDirectory) | Out-Null
    Add-Type -AssemblyName PresentationCore
    $collagePixels = [byte[]]::new(6000 * 4000 * 3)
    $collageBitmap = [System.Windows.Media.Imaging.BitmapSource]::Create(
        6000,
        4000,
        96,
        96,
        [System.Windows.Media.PixelFormats]::Bgr24,
        $null,
        $collagePixels,
        6000 * 3
    )
    $collageEncoder = [System.Windows.Media.Imaging.PngBitmapEncoder]::new()
    $collageEncoder.Frames.Add(
        [System.Windows.Media.Imaging.BitmapFrame]::Create($collageBitmap)
    )
    $firstCollagePhoto = Join-Path $collageDirectory "photo-01.png"
    $collageStream = [IO.File]::Create($firstCollagePhoto)
    try {
        $collageEncoder.Save($collageStream)
    }
    finally {
        $collageStream.Dispose()
    }
    $collagePixels = $null
    $collageBitmap = $null
    $collageEncoder = $null
    for ($index = 1; $index -le 12; $index++) {
        $photo = Join-Path $collageDirectory ("photo-{0:D2}.png" -f $index)
        if ($index -gt 1) {
            [IO.File]::Copy($firstCollagePhoto, $photo)
        }
        [IO.File]::SetLastWriteTimeUtc(
            $photo,
            [DateTime]::UtcNow.AddMinutes(-$index)
        )
    }
    $lastCollagePhoto = Join-Path $collageDirectory "photo-13.png"
    [IO.File]::WriteAllBytes(
        $lastCollagePhoto,
        [Convert]::FromBase64String(
            "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=="
        )
    )
    [IO.File]::SetLastWriteTimeUtc(
        $lastCollagePhoto,
        [DateTime]::UtcNow.AddMinutes(-13)
    )
    Start-TestApplication -ImagePath (Join-Path $collageDirectory "photo-01.png")
    Wait-ForElement -Name "1 / 13" -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null
    Send-ApplicationKey -VirtualKey 0x26
    Wait-ForElement -Name "Full-image collage  4 photos" -Prefix | Out-Null
    Wait-ForSelectionState `
        -Name "Photo 1 of 13 in the active folder view" `
        -Selected $true `
        -ControlType ([System.Windows.Automation.ControlType]::ListItem) | Out-Null
    Send-ApplicationKey -VirtualKey 0x26
    Wait-ForElement -Name "Full-image collage  9 photos" -Prefix | Out-Null
    Send-ApplicationKey -VirtualKey 0x26
    Wait-ForElement -Name "Full-image collage  12 photos" -Prefix | Out-Null
    Wait-ForSelectionState `
        -Name "Photo 1 of 13 in the active folder view" `
        -Selected $true `
        -ControlType ([System.Windows.Automation.ControlType]::ListItem) | Out-Null
    Send-ApplicationKey -VirtualKey 0x27
    Wait-ForSelectionState `
        -Name "Photo 2 of 13 in the active folder view" `
        -Selected $true `
        -ControlType ([System.Windows.Automation.ControlType]::ListItem) | Out-Null
    Send-ApplicationKey -VirtualKey 0x22
    Wait-ForSelectionState `
        -Name "Photo 13 of 13 in the active folder view" `
        -Selected $true `
        -ControlType ([System.Windows.Automation.ControlType]::ListItem) | Out-Null
    Send-ApplicationKey -VirtualKey 0x21
    Wait-ForSelectionState `
        -Name "Photo 1 of 13 in the active folder view" `
        -Selected $true `
        -ControlType ([System.Windows.Automation.ControlType]::ListItem) | Out-Null
    Send-ApplicationKey -VirtualKey 0x1B
    Wait-ForElementAbsent -Name "Full-image collage" -Prefix | Out-Null
    Wait-ForElement -Name "1 / 13" -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null
    Send-ApplicationKey -VirtualKey 0x26
    Wait-ForSelectionState `
        -Name "Photo 1 of 13 in the active folder view" `
        -Selected $true `
        -ControlType ([System.Windows.Automation.ControlType]::ListItem) | Out-Null
    # Re-entry exposes the current photo before background neighbors are ready.
    Wait-ForElement -Name "Full-image collage  4 photos" -Prefix | Out-Null
    Send-ApplicationKey -VirtualKey 0x27
    Wait-ForSelectionState `
        -Name "Photo 2 of 13 in the active folder view" `
        -Selected $true `
        -ControlType ([System.Windows.Automation.ControlType]::ListItem) | Out-Null
    Send-ApplicationKey -VirtualKey 0x0D
    Wait-ForElementAbsent -Name "Full-image collage" -Prefix | Out-Null
    Wait-ForElement -Name "2 / 13" -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null
    Send-ApplicationKey -VirtualKey 0x26
    Wait-ForSelectionState `
        -Name "Photo 2 of 13 in the active folder view" `
        -Selected $true `
        -ControlType ([System.Windows.Automation.ControlType]::ListItem) | Out-Null
    Send-ApplicationKey -VirtualKey 0x28
    Wait-ForElementAbsent -Name "Full-image collage" -Prefix | Out-Null
    Wait-ForElement -Name "2 / 13" -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null

    # Two-up compare: View menu entry and Shift+C shortcut label, pixel-aligned
    # same-size pair, Tab focus switch, End jump to the smaller thirteenth photo
    # (relative alignment), Enter open, folder-end re-entry, and Escape return.
    Activate-Element -Element (Wait-ForElement -Name "View")
    $twoUpCompare = Wait-ForElement -Name "Two-Up Compare" -Prefix
    if ($twoUpCompare.Current.Name -notlike "*Shift+C") {
        throw "Two-Up Compare did not expose its Shift+C keyboard shortcut"
    }
    Activate-Element -Element $twoUpCompare
    Wait-ForSelectionState `
        -Name "Left compare pane, photo-02.png, photo 2 of 13" `
        -Selected $true `
        -ControlType ([System.Windows.Automation.ControlType]::ListItem) | Out-Null
    Wait-ForSelectionState `
        -Name "Right compare pane, photo-03.png, photo 3 of 13" `
        -Selected $false `
        -ControlType ([System.Windows.Automation.ControlType]::ListItem) | Out-Null
    Wait-ForResult -Description "two-up compare pixel-aligned status" -Probe {
        $status = Get-Element -Name "Two-up compare" -Prefix -ControlType (
            [System.Windows.Automation.ControlType]::Text
        )
        if ($null -ne $status -and
            $status.Current.Name -like "*Pixel-aligned*" -and
            $status.Current.Name -notlike "*Tab switches side*") {
            return $status
        }
        return $null
    } | Out-Null
    Send-ApplicationKey -VirtualKey 0x09
    Wait-ForSelectionState `
        -Name "Right compare pane, photo-03.png, photo 3 of 13" `
        -Selected $true `
        -ControlType ([System.Windows.Automation.ControlType]::ListItem) | Out-Null
    Wait-ForSelectionState `
        -Name "Left compare pane, photo-02.png, photo 2 of 13" `
        -Selected $false `
        -ControlType ([System.Windows.Automation.ControlType]::ListItem) | Out-Null
    Send-ApplicationKey -VirtualKey 0x23
    Wait-ForSelectionState `
        -Name "Right compare pane, photo-13.png, photo 13 of 13" `
        -Selected $true `
        -ControlType ([System.Windows.Automation.ControlType]::ListItem) | Out-Null
    Wait-ForResult -Description "two-up compare relative alignment status" -Probe {
        $status = Get-Element -Name "Two-up compare" -Prefix -ControlType (
            [System.Windows.Automation.ControlType]::Text
        )
        if ($null -ne $status -and $status.Current.Name -like "*Relative alignment*") {
            return $status
        }
        return $null
    } | Out-Null
    Send-ApplicationKey -VirtualKey 0x0D
    Wait-ForElementAbsent -Name "Two-up compare" -Prefix | Out-Null
    Wait-ForElement -Name "13 / 13" -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null
    Activate-Element -Element (Wait-ForElement -Name "View")
    Activate-Element -Element (Wait-ForElement -Name "Two-Up Compare" -Prefix)
    Wait-ForSelectionState `
        -Name "Left compare pane, photo-12.png, photo 12 of 13" `
        -Selected $false `
        -ControlType ([System.Windows.Automation.ControlType]::ListItem) | Out-Null
    Wait-ForSelectionState `
        -Name "Right compare pane, photo-13.png, photo 13 of 13" `
        -Selected $true `
        -ControlType ([System.Windows.Automation.ControlType]::ListItem) | Out-Null
    Send-ApplicationKey -VirtualKey 0x1B
    Wait-ForElementAbsent -Name "Two-up compare" -Prefix | Out-Null
    Wait-ForElement -Name "13 / 13" -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null

    # Failed-load rating safety recovery (#202) and keyboard two-up Unrated
    # culling flow (#364): 3 unrated JPEGs plus 1 corrupt JPEG.
    Stop-TestApplication
    [IO.Directory]::CreateDirectory($cullDirectory) | Out-Null
    [IO.File]::WriteAllText($folderSortFile, "name")
    foreach ($cullName in @("cull-a.jpg", "cull-b.jpg", "cull-c.jpg")) {
        $cullPath = Join-Path $cullDirectory $cullName
        $cullPixels = [byte[]]@(40, 120, 200, 255)
        $cullBitmap = [System.Windows.Media.Imaging.BitmapSource]::Create(
            1, 1, 96, 96,
            [System.Windows.Media.PixelFormats]::Bgra32,
            $null, $cullPixels, 4
        )
        $cullEncoder = [System.Windows.Media.Imaging.JpegBitmapEncoder]::new()
        $cullEncoder.Frames.Add([System.Windows.Media.Imaging.BitmapFrame]::Create($cullBitmap))
        $cullStream = [IO.File]::Create($cullPath)
        try {
            $cullEncoder.Save($cullStream)
        }
        finally {
            $cullStream.Dispose()
        }
    }
    [IO.File]::WriteAllBytes(
        (Join-Path $cullDirectory "cull-corrupt.jpg"),
        [byte[]]@(0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x02)
    )
    Start-TestApplication -ImagePath (Join-Path $cullDirectory "cull-a.jpg")
    Wait-ForElement -Name "cull-a.jpg" -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null
    Wait-ForElement -Name "Rating: Unrated" -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null
    Send-ApplicationKey -VirtualKey 0x27
    Wait-ForElement -Name "cull-b.jpg" -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null
    Send-ApplicationKey -VirtualKey 0x27
    Wait-ForElement -Name "cull-c.jpg" -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null
    Send-ApplicationKey -VirtualKey 0x27
    Wait-ForElement -Name "Could not open cull-corrupt.jpg" -Prefix | Out-Null
    Send-ApplicationKey -VirtualKey 0x34
    Wait-ForElement -Name "cull-corrupt.jpg could not be opened. Move to a photo to rate it." | Out-Null
    Send-ApplicationKey -VirtualKey 0x25
    Wait-ForElement -Name "cull-c.jpg" -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null
    Send-ApplicationKey -VirtualKey 0x34
    $cullModal = Wait-ForElement -Name "Save rating 4 of 5?" -Prefix -ControlType (
        [System.Windows.Automation.ControlType]::Window
    )
    if ($cullModal.Current.Name -notlike "*File: cull-c.jpg.*") {
        throw "cull rating disclosure did not name cull-c.jpg: $($cullModal.Current.Name)"
    }
    Activate-Element -Element (Wait-ForElement -Name "Save rating" -Root $cullModal -ControlType (
        [System.Windows.Automation.ControlType]::Button
    ))
    Wait-ForElement -Name "Rating 4 of 5 saved for cull-c.jpg." | Out-Null
    Send-ApplicationKey -VirtualKey 0x30
    Wait-ForElement -Name "Rating cleared for cull-c.jpg." | Out-Null

    Open-ViewSubmenu `
        -Name "Rating Filter: All images" `
        -ExpectedChildName "All images" `
        -ExpectedChildControlType ([System.Windows.Automation.ControlType]::RadioButton)
    Select-Element -Element (Wait-ForSelectionState -Name "Rating filter: Unrated" -Selected $false)
    Send-ApplicationKey -VirtualKey 0x24
    Wait-ForElement -Name "cull-a.jpg" -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null
    Activate-Element -Element (Wait-ForElement -Name "View")
    Activate-Element -Element (Wait-ForElement -Name "Two-Up Compare" -Prefix)
    Wait-ForSelectionState `
        -Name "Left compare pane, cull-a.jpg, photo 1 of 3" `
        -Selected $true `
        -ControlType ([System.Windows.Automation.ControlType]::ListItem) | Out-Null
    Wait-ForSelectionState `
        -Name "Right compare pane, cull-b.jpg, photo 2 of 3" `
        -Selected $false `
        -ControlType ([System.Windows.Automation.ControlType]::ListItem) | Out-Null
    Send-ApplicationKey -VirtualKey 0x34
    Wait-ForElement -Name "Rating 4 of 5 saved for cull-a.jpg." | Out-Null
    Wait-ForSelectionState `
        -Name "Left compare pane, cull-c.jpg, photo 2 of 2" `
        -Selected $true `
        -ControlType ([System.Windows.Automation.ControlType]::ListItem) | Out-Null
    Wait-ForSelectionState `
        -Name "Right compare pane, cull-b.jpg, photo 1 of 2" `
        -Selected $false `
        -ControlType ([System.Windows.Automation.ControlType]::ListItem) | Out-Null
    $compareSwappedStatus = Wait-ForElement -Name "Two-up compare" -Prefix -ControlType (
        [System.Windows.Automation.ControlType]::Text
    )
    $swappedDeadline = [DateTime]::UtcNow.AddSeconds(10)
    while ($compareSwappedStatus.Current.Name -notlike "*Pixel-aligned*") {
        if ([DateTime]::UtcNow -ge $swappedDeadline) {
            throw "Swapped compare pane did not finish loading: '$($compareSwappedStatus.Current.Name)'"
        }
        Start-Sleep -Milliseconds 50
        $compareSwappedStatus = Wait-ForElement -Name "Two-up compare" -Prefix -ControlType (
            [System.Windows.Automation.ControlType]::Text
        )
    }
    Send-ApplicationKey -VirtualKey 0x33
    Wait-ForElementAbsent -Name "Two-up compare" -Prefix | Out-Null
    Wait-ForElement -Name "cull-b.jpg" -ControlType (
        [System.Windows.Automation.ControlType]::Text
    ) | Out-Null
    Wait-ForElement -Name "Rating 3 of 5 saved for cull-c.jpg. Returned to single-photo view." | Out-Null

    Stop-TestApplication
    Add-Type -AssemblyName System.Drawing
    [IO.Directory]::CreateDirectory($navigationDirectory) | Out-Null
    [IO.File]::WriteAllText($folderSortFile, "name")
    for ($index = 1; $index -le 319; $index++) {
        $bitmap = [Drawing.Bitmap]::new(100 + $index, 60)
        try {
            $graphics = [Drawing.Graphics]::FromImage($bitmap)
            try {
                $graphics.Clear([Drawing.Color]::FromArgb($index % 255, 80, 200))
            }
            finally { $graphics.Dispose() }
            $bitmap.Save((Join-Path $navigationDirectory ("image{0:D3}.png" -f $index)))
        }
        finally { $bitmap.Dispose() }
    }
    Start-TestApplication -ImagePath (Join-Path $navigationDirectory "image017.png")
    $previousNavigationIndex = $null
    foreach ($index in @(17, 18, 19, 18, 17, 16)) {
        if ($null -ne $previousNavigationIndex) {
            $key = if ($index -gt $previousNavigationIndex) { 0x27 } else { 0x25 }
            Send-ApplicationKey -VirtualKey $key
        }
        Wait-ForElement -Name ("image{0:D3}.png" -f $index) | Out-Null
        Wait-ForElement -Name ("{0} {1} 60" -f (100 + $index), [char]0xD7) | Out-Null
        Wait-ForElement -Name "$index / 319" | Out-Null
        Wait-ForElementAbsent -Name "Could not open" -Prefix | Out-Null
        $previousNavigationIndex = $index
    }
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($script:Window)
    $bounds = $root.Current.BoundingRectangle
    $centerX = [int]($bounds.Left + $bounds.Width / 2)
    $centerY = [int]($bounds.Top + $bounds.Height / 2)
    if (-not [ViewrAccessibilityNativeMethods]::HoverScreenPoint($script:Window, $centerX, $centerY)) {
        throw "could not hover the synthetic image canvas"
    }
    $cursorSize = [int][Math]::Round(
        24 * [Math]::Clamp(
            [double][ViewrAccessibilityNativeMethods]::GetDpiForWindow($script:Window) / 96,
            1.0, 4.0
        ),
        [MidpointRounding]::AwayFromZero
    )
    $hotspot = [int][Math]::Floor($cursorSize / 2)
    $cursorPrefix = "${cursorSize}x${cursorSize}@${hotspot},${hotspot}:"
    $openHand = Wait-ForResult -Description "the DPI-scaled open hand over the image" -Probe {
        $fingerprint = Get-CursorFingerprint
        if ($null -ne $fingerprint -and $fingerprint.StartsWith($cursorPrefix)) {
            return $fingerprint
        }
        return $null
    }
    try {
        if (-not [ViewrAccessibilityNativeMethods]::SendLeftButton($script:Window, $true)) {
            throw "could not press the pan button"
        }
        Wait-ForResult -Description "a distinct closed hand while panning" -Probe {
            $cursor = Get-CursorFingerprint
            if ($null -ne $cursor -and $cursor.StartsWith($cursorPrefix) -and $cursor -ne $openHand) {
                return $cursor
            }
            return $null
        } | Out-Null
    }
    finally {
        if (-not [ViewrAccessibilityNativeMethods]::SendLeftButton($script:Window, $false)) {
            throw "could not release the pan button"
        }
    }
    Wait-ForResult -Description "the open hand after releasing pan" -Probe {
        $cursor = Get-CursorFingerprint
        if ($cursor -eq $openHand) { return $cursor }
        return $null
    } | Out-Null

    Activate-Element -Element (Wait-ForElement -Name "File")
    $exit = Wait-ForElement -Name "Exit" -Prefix
    if ($exit.Current.Name -notlike "*Ctrl+Q") {
        throw "Exit did not expose its keyboard shortcut"
    }
    Activate-Element -Element $exit
    if (-not $script:Process.WaitForExit(5000) -or $script:Process.ExitCode -ne 0) {
        throw "File Exit did not close viewr cleanly"
    }
    Stop-TestApplication
    Start-TestApplication -ImagePath (Join-Path $navigationDirectory "image017.png")
    Wait-ForElement -Name "image017.png" | Out-Null
    Activate-Element -Element (Wait-ForElement -Name "File")
    Wait-ForElement -Name "Exit" -Prefix | Out-Null
    if (-not [ViewrAccessibilityNativeMethods]::SendControlKeyPress($script:Window, 0x51)) {
        throw "could not deliver Ctrl+Q to the test application"
    }
    if (-not $script:Process.WaitForExit(5000) -or $script:Process.ExitCode -ne 0) {
        throw "Ctrl+Q did not close viewr cleanly with a menu open"
    }

    Write-Output (
        "accessibility-smoke: PASS; native UIA tree, focusability, panel state, " +
        "actions, first-run scope, stable initial window size, conventional Trash " +
        "controls, folder-sort preference and restart, default-app guide, explicit update handoff, " +
        "About, current appearance and restart, " +
        "Spot Heal, source privacy, native Open With discovery, panel shortcuts, dock positions, " +
        "metadata state, disabled trash recovery, previews, navigation, rating disclosure, " +
        "numeric rating keys, threshold filtering, no-match recovery, restart persistence, " +
        "external file replacement with unsaved edits, last-good-frame after delete, " +
        "stepped four, nine, and twelve large-photo collage load, group paging, Escape, Enter, and Down navigation, " +
        "two-up compare View menu and Shift+C shortcut label, pane focus, pixel-aligned and relative alignment, Enter, and Escape, " +
        "direct-file navigation across 319 images, distinct Windows pan cursors, menu Exit and Ctrl+Q, " +
        "and Windows Shell Property System interoperability verified; GExiv2 $gexiv2Status"
    )
}
finally {
    Stop-TestApplication
    foreach ($path in @($firstImage, $secondImage, $ratedImage)) {
        if ([IO.File]::Exists($path)) {
            [IO.File]::Delete($path)
        }
    }
    if ([IO.File]::Exists($appearanceFile)) {
        [IO.File]::Delete($appearanceFile)
    }
    if ([IO.File]::Exists($folderSortFile)) {
        [IO.File]::Delete($folderSortFile)
    }
    if ([IO.Directory]::Exists($appearanceDirectory)) {
        [IO.Directory]::Delete($appearanceDirectory, $false)
    }
    if ([IO.Directory]::Exists($collageDirectory)) {
        for ($index = 1; $index -le 13; $index++) {
            $photo = Join-Path $collageDirectory ("photo-{0:D2}.png" -f $index)
            if ([IO.File]::Exists($photo)) {
                [IO.File]::Delete($photo)
            }
        }
        [IO.Directory]::Delete($collageDirectory, $false)
    }
    if ([IO.Directory]::Exists($cullDirectory)) {
        foreach ($cullName in @("cull-a.jpg", "cull-b.jpg", "cull-c.jpg", "cull-corrupt.jpg")) {
            $cullPath = Join-Path $cullDirectory $cullName
            if ([IO.File]::Exists($cullPath)) { [IO.File]::Delete($cullPath) }
        }
        [IO.Directory]::Delete($cullDirectory, $false)
    }
    if ([IO.Directory]::Exists($navigationDirectory)) {
        for ($index = 1; $index -le 319; $index++) {
            $photo = Join-Path $navigationDirectory ("image{0:D3}.png" -f $index)
            if ([IO.File]::Exists($photo)) { [IO.File]::Delete($photo) }
        }
        [IO.Directory]::Delete($navigationDirectory, $false)
    }
    if ([IO.Directory]::Exists($testDirectory)) {
        [IO.Directory]::Delete($testDirectory, $false)
    }
}
