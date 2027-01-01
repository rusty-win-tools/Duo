using Microsoft.UI.Input;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Windows.ApplicationModel.DataTransfer;
using Windows.Foundation;
using Windows.Storage;
using Windows.System;
using Windows.UI.Core;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private void WireBoard()
    {
        AddAccelerator(VirtualKey.O, VirtualKeyModifiers.Control, async () => await GuardAsync(Open));
        AddAccelerator(VirtualKey.N, VirtualKeyModifiers.Control, async () => await GuardAsync(() => NewBoard(1600, 900)));
        AddAccelerator(VirtualKey.S, VirtualKeyModifiers.Control, async () => await GuardAsync(() => Save(true)));
        AddAccelerator(VirtualKey.E, VirtualKeyModifiers.Control, async () => await GuardAsync(() => Save(false)));
        var menu = new MenuFlyout();
        void Add(string title, Func<Task> execute)
        {
            var item = new MenuFlyoutItem { Text = title };
            item.Click += async (_, _) => await GuardAsync(execute);
            menu.Items.Add(item);
        }
        Add("Start pairing…", StartPairing);
        Add("Open picture or board…", Open);
        Add("Save project…", () => Save(true));
        Add("Export PNG…", () => Save(false));
        surface.ContextFlyout = menu;
        Root.AllowDrop = true;
        Root.DragOver += (_, e) =>
        {
            if (mice == null && e.DataView.Contains(StandardDataFormats.StorageItems))
                e.AcceptedOperation = DataPackageOperation.Copy;
        };
        Root.Drop += async (_, e) =>
        {
            if (mice != null || !e.DataView.Contains(StandardDataFormats.StorageItems)) return;
            var deferral = e.GetDeferral();
            try
            {
                await GuardAsync(async () =>
                {
                    var items = await e.DataView.GetStorageItemsAsync();
                    if (items.Count != 1 || items[0] is not StorageFile item)
                        throw new InvalidOperationException("Drop one .duo, PNG, JPEG, BMP or WebP file.");
                    await ReviewBoard([item.Path]);
                });
            }
            finally { deferral.Complete(); }
        };
    }

    private Button Preset(int w, int h) => ActionButton($"{w} × {h}", () => NewBoard(w, h));

    private async Task NewBoard(int w, int h)
    {
        if (!Ready() || !await Discard()) return;
        await Load(new { op = "new", width = w, height = h, discard = true });
        GoTo(0);
    }

    private async Task ReviewBoard(string[] paths)
    {
        if (paths.Length != 1 || !LocalInputPaths(paths) || System.IO.Path.GetExtension(paths[0]).ToLowerInvariant() is not
              (".duo" or ".png" or ".jpg" or ".jpeg" or ".bmp" or ".webp"))
            throw new InvalidOperationException("Open one .duo, PNG, JPEG, BMP or WebP file at a time.");
        if (Ready()) await OpenPicture(paths);
    }

    private async Task StartPairing()
    {
        if (hostIndex != 0) GoTo(0);
        await Pair();
    }

    private static bool Pressed(VirtualKey key) =>
        (InputKeyboardSource.GetKeyStateForCurrentThread(key) & CoreVirtualKeyStates.Down) != 0;

    private async void BoardKeys(object sender, KeyRoutedEventArgs e)
    {
        if (hostDialog || hostCheckingClose || hostClosing) return;
        if (e.Key == VirtualKey.F6)
        {
            e.Handled = true;
            if (!e.KeyStatus.WasKeyDown) await GuardAsync(StartPairing);
            return;
        }
        if (mice != null && e.Key is VirtualKey.Menu or VirtualKey.LeftWindows or VirtualKey.RightWindows or VirtualKey.Tab)
            Pause();
        if (e.Key == VirtualKey.Escape && (mice != null || contacts.Count > 0))
        {
            Pause();
            e.Handled = true;
            return;
        }
        if (!Pressed(VirtualKey.Control) || Pressed(VirtualKey.Menu)) return;
        if (e.Key is not (VirtualKey.Z or VirtualKey.Y))
        {
            if (mice != null && e.Key is VirtualKey.Number1 or VirtualKey.Number2 or VirtualKey.B or VirtualKey.J) Pause();
            return;
        }
        if (hostIndex != 0 || (mice == null && FocusManager.GetFocusedElement(Root.XamlRoot) is TextBox or NumberBox)) return;
        e.Handled = true;
        int who = Pressed(VirtualKey.Shift) ? 1 : 0;
        if (drawing[who] != null) Cancel(who);
        else await GuardAsync(() => Control(who, e.Key == VirtualKey.Y ? "redo" : "undo"));
    }

    private void Adjust(int who, double change)
    {
        double current = width[who].Value;
        width[who].Value = Math.Clamp((double.IsFinite(current) ? current : 6) + change, 1, 48);
    }

    private void Choose(int who, int index)
    {
        Cancel(who);
        currentTool[who] = index;
        for (int i = 0; i < Tools.Length; i++) tools[who][i].IsChecked = i == index;
        ShowToolHint();
        if (board?.Players[who].Selection != null) RequestControl(who, "clear");
    }

    private async void RequestControl(int who, string action) => await GuardAsync(() => Control(who, action));

    private bool Hit(FrameworkElement element, Point point)
    {
        if (!element.IsLoaded || element.Visibility != Visibility.Visible) return false;
        var local = Root.TransformToVisual(element).TransformPoint(point);
        return local.X >= 0 && local.X < element.ActualWidth && local.Y >= 0 && local.Y < element.ActualHeight;
    }

    private bool HitTools(int who, Point position)
    {
        for (int i = 0; i < Tools.Length; i++)
            if (Hit(tools[who][i], position)) { Choose(who, i); return true; }
        if (Hit(thinner[who], position)) Adjust(who, -1);
        else if (Hit(thicker[who], position)) Adjust(who, 1);
        else if (Hit(color[who], position)) RequestControl(who, "color");
        else if (back[who].IsEnabled && Hit(back[who], position)) RequestControl(who, "undo");
        else if (forward[who].IsEnabled && Hit(forward[who], position)) RequestControl(who, "redo");
        else return false;
        return true;
    }

    private void Disconnect(nint handle)
    {
        int who = Array.IndexOf(devices, handle);
        if (who < 0) return;
        Cancel(who);
        devices[who] = 0;
        cursors[who].Children.Clear();
        status.Text = $"{Names[who]} disconnected. Left-click a replacement mouse to pair. Esc or F6 pauses.";
    }
}
