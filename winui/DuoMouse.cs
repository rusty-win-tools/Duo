using System.ComponentModel;
using System.Runtime.InteropServices;

namespace RustyPreview;

// Scoped to the foreground Duo HWND. The registering thread also owns disposal.
internal sealed class DuoMouse : IDisposable
{
    internal readonly record struct Motion(nint Device, int X, int Y, bool Absolute, ushort Buttons, double Wheel);

    [StructLayout(LayoutKind.Sequential)]
    private struct Device
    {
        public ushort Page, Usage;
        public uint Flags;
        public nint Target;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct Header
    {
        public uint Type, Size;
        public nint Handle;
        public nuint Param;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct MouseInput
    {
        public Header Header;
        public ushort Flags, Padding, Buttons;
        public short Data;
        public uint Raw;
        public int X, Y;
        public uint Extra;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct Bounds
    {
        public int Left, Top, Right, Bottom;
    }

    private delegate nint Procedure(nint window, uint message, nuint wParam, nint lParam, nuint id, nuint data);
    [DllImport("comctl32.dll")] private static extern bool SetWindowSubclass(nint window, Procedure callback, nuint id, nuint data);
    [DllImport("comctl32.dll")] private static extern bool RemoveWindowSubclass(nint window, Procedure callback, nuint id);
    [DllImport("comctl32.dll")] private static extern nint DefSubclassProc(nint window, uint message, nuint wParam, nint lParam);
    [DllImport("user32.dll", SetLastError = true)] private static extern bool RegisterRawInputDevices(in Device device, uint count, uint size);
    [DllImport("user32.dll", SetLastError = true)] private static extern uint GetRegisteredRawInputDevices([Out] Device[]? devices, ref uint count, uint size);
    [DllImport("user32.dll", SetLastError = true)] private static extern uint GetRawInputData(nint input, uint command, out MouseInput data, ref uint size, uint header);
    [DllImport("user32.dll")] private static extern nint GetForegroundWindow();
    [DllImport("user32.dll")] private static extern nint SetCursor(nint cursor);
    [DllImport("user32.dll")] private static extern bool GetWindowRect(nint window, out Bounds rect);
    [DllImport("user32.dll")] private static extern bool GetClipCursor(out Bounds rect);
    [DllImport("user32.dll")] private static extern bool ClipCursor(in Bounds rect);

    private const uint Input = 0x00FF, DeviceChange = 0x00FE, Foreground = 0, Removed = 2;
    private const uint NotifyChanges = 0x2000, NoLegacy = 0x30, CaptureMouse = 0x200;
    private static readonly uint DeviceSize = (uint)Marshal.SizeOf<Device>();
    private static readonly Device Remove = new() { Page = 1, Usage = 2, Flags = 1 };
    private readonly nint window;
    private readonly Procedure callback;
    private readonly Device previous;
    private readonly Bounds priorBounds, clip;
    private readonly Action<Motion> received;
    private readonly Action<string> pause;
    private readonly Action<nint> removed;
    private readonly nint cursor;
    private bool registered, clipped, listening;

    internal DuoMouse(nint hwnd, Action<Motion> received, Action<nint> removed, Action<string> pause)
    {
        window = hwnd;
        this.received = received;
        this.removed = removed;
        this.pause = pause;
        callback = OnMessage;
        if (GetForegroundWindow() != hwnd || !GetWindowRect(hwnd, out clip) || !GetClipCursor(out priorBounds))
            throw new InvalidOperationException("Bring Duo to the foreground to start pairing.");
        uint count = 0;
        if (GetRegisteredRawInputDevices(null, ref count, DeviceSize) == uint.MaxValue)
            throw new Win32Exception();
        previous = Remove;
        if (count > 0)
        {
            var devices = new Device[count];
            if (GetRegisteredRawInputDevices(devices, ref count, DeviceSize) == uint.MaxValue)
                throw new Win32Exception();
            foreach (var device in devices)
                if (device.Page == 1 && device.Usage == 2) previous = device;
        }
        if (!SetWindowSubclass(hwnd, callback, 0xD00, 0))
            throw new InvalidOperationException("Duo could not receive mouse input.");
        listening = true;
        try
        {
            var mouse = new Device { Page = 1, Usage = 2, Flags = NotifyChanges | NoLegacy | CaptureMouse, Target = hwnd };
            registered = RegisterRawInputDevices(mouse, 1, DeviceSize);
            if (!registered) throw new Win32Exception();
            clipped = GetForegroundWindow() == hwnd && ClipCursor(clip);
            if (!clipped) throw new InvalidOperationException("Cannot keep the pointer inside Duo.");
            if (GetClipCursor(out var actual)) clip = actual;
            cursor = SetCursor(0);
        }
        catch
        {
            Dispose();
            throw;
        }
    }

    private nint OnMessage(nint hwnd, uint message, nuint wParam, nint lParam, nuint id, nuint data)
    {
        try
        {
            if (registered && (message == 0x82 || (message == 0x1C && wParam == 0)
                || message is Input or DeviceChange && GetForegroundWindow() != hwnd))
                pause("Focus changed. Pair again to resume.");
            else if (registered && message == 0x20 && GetForegroundWindow() == hwnd)
            {
                SetCursor(0);
                return 1;
            }
            else if (registered && message == DeviceChange && wParam == Removed && lParam != 0)
                removed(lParam);
            else if (registered && message == Input && wParam == Foreground)
            {
                uint size = (uint)Marshal.SizeOf<MouseInput>();
                uint read = GetRawInputData(lParam, 0x10000003, out var input, ref size, (uint)Marshal.SizeOf<Header>());
                if (read == uint.MaxValue) throw new Win32Exception();
                if (read >= Marshal.SizeOf<MouseInput>() && input.Header.Type == 0 && input.Header.Handle != 0)
                {
                    var wheel = (input.Buttons & 0x400) != 0 ? input.Data / 120.0 : 0;
                    received(new Motion(input.Header.Handle, input.X, input.Y, (input.Flags & 1) != 0, input.Buttons, wheel));
                }
            }
        }
        catch (Exception error)
        {
            Dispose();
            pause($"Input paused: {error.Message}");
        }
        return DefSubclassProc(hwnd, message, wParam, lParam);
    }

    public void Dispose()
    {
        if (clipped && GetClipCursor(out var current) && current.Equals(clip)) ClipCursor(priorBounds);
        clipped = false;
        if (registered)
        {
            registered = false;
            if (cursor != 0) SetCursor(cursor);
            if (!RegisterRawInputDevices(previous, 1, DeviceSize)) RegisterRawInputDevices(Remove, 1, DeviceSize);
        }
        if (listening) RemoveWindowSubclass(window, callback, 0xD00);
        listening = false;
    }
}
