using System.Runtime.InteropServices.WindowsRuntime;
using System.Text.Json;
using Microsoft.UI;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using Microsoft.UI.Xaml.Shapes;
using Windows.Foundation;
using Windows.System;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private sealed record Mark(string Shape, double Width, int[] Rgb, double[][] Points);
    private sealed record Layer(int Who, Mark Mark);
    private sealed record Pick(double[] Rect, int? Owner);
    private sealed record Player(int[] Ink, bool Undo, bool Redo, Pick? Selection);
    private sealed record Picture(int Width, int Height, int Rows, bool Transparent);
    private sealed record Board(string Name, int Width, int Height, bool Dirty, Player[] Players, Layer[] Layers);
    private sealed record Gesture(string Tool, double Width, int[] Rgb, List<double[]> Points);
    private static readonly string[] Tools = ["Pen", "Arrow", "Box", "Select", "Point"];
    private static readonly string[] ToolHints =
    [
        "Drag to draw freehand.", "Drag toward the arrow tip.", "Drag between opposite corners.",
        "Pick a mark to see its author, or drag to measure a region.", "Hold to spotlight an area without leaving ink."
    ];
    private static readonly string[] Names = ["A", "B"];
    private static readonly SolidColorBrush[] Badges = [new(Colors.RoyalBlue), new(Windows.UI.Color.FromArgb(255, 190, 66, 16))];
    private readonly JsonSerializerOptions options = new() { PropertyNameCaseInsensitive = true };
    private readonly Grid sheet = new() { Background = new SolidColorBrush(Colors.White) };
    private readonly Microsoft.UI.Xaml.Shapes.Path checker = new()
    {
        Fill = new SolidColorBrush(Colors.LightGray), Stretch = Stretch.None, IsHitTestVisible = false
    };
    private readonly Image backdrop = new() { Stretch = Stretch.Fill, IsHitTestVisible = false };
    private readonly Canvas marks = new() { IsHitTestVisible = false };
    private readonly Canvas[] live = [new(), new()], cursors = [new(), new()];
    private readonly Canvas surface = new() { Background = new SolidColorBrush(Colors.Transparent), ManipulationMode = ManipulationModes.None };
    private readonly Viewbox fit = new() { Stretch = Stretch.Uniform };
    private readonly Grid drawingArea = new();
    private readonly Canvas review = new() { IsHitTestVisible = false };
    private readonly Canvas[] pointing = [new(), new()];
    private readonly ContentControl boardFocus = new()
    {
        IsTabStop = true, UseSystemFocusVisuals = true,
        HorizontalContentAlignment = HorizontalAlignment.Stretch, VerticalContentAlignment = VerticalAlignment.Stretch
    };
    private readonly TextBlock status = Note("Preparing board…"), boardInfo = RustyUi.Cell("", muted: true);
    private readonly TextBlock count = Note("");
    private readonly TextBlock[] toolNames = [RustyUi.Cell(""), RustyUi.Cell("")];
    private readonly TextBlock[] strokeWidths = [RustyUi.Cell("", true), RustyUi.Cell("", true)];
    private readonly TextBlock[] markCounts = [RustyUi.Cell("", true), RustyUi.Cell("", true)];
    private readonly ProgressRing progress = new() { Height = 34, Width = 34, IsHitTestVisible = false };
    private readonly int[] currentTool = [0, 1];
    private readonly ToggleButton[][] tools = [new ToggleButton[Tools.Length], new ToggleButton[Tools.Length]];
    private readonly Button[] thinner = [new(), new()], thicker = [new(), new()];
    private readonly NumberBox[] width = [new(), new()];
    private readonly Button[] color = [new(), new()], back = new Button[2], forward = new Button[2];
    private readonly Ellipse[] swatches = [new(), new()];
    private readonly RadioButton[] author = [new(), new()];
    private readonly Slider sensitivity = new() { Minimum = 0.2, Maximum = 2.5, StepFrequency = 0.05, Value = 1 };
    private readonly Button pairing = new() { Content = "Pair mice" };
    private readonly Gesture?[] drawing = new Gesture?[2];
    private readonly Dictionary<uint, int> contacts = [];
    private readonly nint[] devices = new nint[2];
    private readonly Point[] positions = new Point[2];
    private DuoMouse? mice;
    private Board? board;
    private bool loading, transparent;
    private int pending;

    private static TextBlock Note(string text)
    {
        var note = Caption(text);
        note.TextWrapping = TextWrapping.Wrap;
        return note;
    }

    private static StackPanel Group(params UIElement[] items)
    {
        var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 4 };
        foreach (var item in items) row.Children.Add(item);
        return row;
    }

    private static StackPanel AuthorLabel(int who) => Group(
        new Ellipse { Width = 10, Height = 10, Fill = Badges[who] }, Label(Names[who]));

    private void BuildPages()
    {
        ReceivePathsAsync = ReviewBoard;
        WireBoard();
        CanClosePreviewAsync = async () =>
        {
            if (loading || pending > 0 || drawing.Any(d => d != null)) { Notify("Finish the current gesture or file operation before closing."); return false; }
            Pause();
            return await Discard();
        };
        var page = new Grid { RowSpacing = 8 };
        page.RowDefinitions.Add(new() { Height = GridLength.Auto });
        page.RowDefinitions.Add(new());
        page.RowDefinitions.Add(new() { Height = GridLength.Auto });
        page.RowDefinitions.Add(new() { Height = GridLength.Auto });
        page.Children.Add(ToolRow(0));
        var other = ToolRow(1);
        Grid.SetRow(other, 2);
        page.Children.Add(other);
        sheet.Children.Add(checker);
        sheet.Children.Add(backdrop);
        sheet.Children.Add(marks);
        foreach (var canvas in live)
        {
            canvas.IsHitTestVisible = false;
            sheet.Children.Add(canvas);
        }
        foreach (var canvas in cursors)
        {
            canvas.IsHitTestVisible = false;
            Grid.SetRowSpan(canvas, Root.RowDefinitions.Count);
            Canvas.SetZIndex(canvas, 10);
            Root.Children.Add(canvas);
        }
        sheet.Children.Add(surface);
        fit.Child = sheet;
        drawingArea.Children.Add(fit);
        drawingArea.Children.Add(review);
        foreach (var layer in pointing)
        {
            layer.IsHitTestVisible = false;
            drawingArea.Children.Add(layer);
        }
        drawingArea.Children.Add(progress);
        drawingArea.SizeChanged += (_, e) =>
        {
            drawingArea.Clip = new RectangleGeometry { Rect = new(0, 0, e.NewSize.Width, e.NewSize.Height) };
            RefreshPaper();
        };
        boardFocus.Content = drawingArea;
        AutomationProperties.SetName(boardFocus, "Shared board. F6 pairs mice; Escape cancels and pauses.");
        var surround = Card(boardFocus);
        surround.Padding = new(6);
        Grid.SetRow(surround, 1);
        page.Children.Add(surround);
        var footer = RustyUi.Cells((boardInfo, 1), (status, 1.75));
        Grid.SetRow(footer, 3);
        page.Children.Add(footer);
        AutomationProperties.SetName(surface, "Shared annotation board");
        surface.PointerPressed += StartContact;
        surface.PointerMoved += MoveContact;
        surface.PointerReleased += EndContact;
        surface.PointerCanceled += LostContact;
        surface.PointerCaptureLost += LostContact;
        pairing.Click += async (_, _) => await GuardAsync(Pair);
        ToolTipService.SetToolTip(pairing, "Pair or pause two mice (F6)");
        Root.PreviewKeyDown += BoardKeys;
        Activated += (_, e) => { if (e.WindowActivationState == WindowActivationState.Deactivated) Pause(); };
        AppWindow.Changed += (_, e) => { if (mice != null && (e.DidPositionChange || e.DidSizeChange)) Pause(); };
        AddPage("Whiteboard", "\uE76E", page, async () =>
        {
            if (board == null && !loading) await Load(new { op = "state" });
            else RefreshPaper();
        }, RustyUi.Toolbar(pairing, ActionButton("Open", Open), ActionButton("Export PNG", () => Save(false)),
            ActionButton("Save as", () => Save(true), true)));
        AddPage("Boards & pairing", "\uE8B7", Boards(), () =>
        {
            Pause();
            ShowAuthors();
            return Task.CompletedTask;
        });
    }

    private FrameworkElement ToolRow(int who)
    {
        string name = Names[who];
        var radio = author[who];
        radio.GroupName = "Author";
        radio.Content = AuthorLabel(who);
        radio.MinWidth = 0;
        radio.IsChecked = who == 0;
        AutomationProperties.SetName(radio, $"Draw as {name}");
        ToolTipService.SetToolTip(radio, $"Use {name} for the first pointer");
        radio.Checked += (_, _) => ShowToolHint();
        var row = RustyUi.Toolbar(radio);
        foreach (var (title, index) in Tools.Select((text, i) => (text, i)))
        {
            var button = tools[who][index] = new ToggleButton
            {
                Padding = new(7, 5, 7, 5), Content = title, IsChecked = currentTool[who] == index
            };
            AutomationProperties.SetName(button, $"{name} {title}");
            ToolTipService.SetToolTip(button, $"{name} · {title} — {ToolHints[index]}");
            button.Click += (_, _) => Choose(who, index);
            row.Children.Add(button);
        }
        width[who].Minimum = 1;
        width[who].Maximum = 48;
        width[who].Value = 6;
        width[who].Width = 58;
        width[who].MinWidth = 52;
        ToolTipService.SetToolTip(width[who], "Stroke width in pixels (1–48)");
        thinner[who].Content = "−";
        thicker[who].Content = "+";
        thinner[who].Click += (_, _) => Adjust(who, -1);
        thicker[who].Click += (_, _) => Adjust(who, 1);
        AutomationProperties.SetName(thinner[who], $"{name} thinner");
        AutomationProperties.SetName(thicker[who], $"{name} thicker");
        AutomationProperties.SetName(width[who], $"{name} stroke width in pixels");
        swatches[who].Width = swatches[who].Height = 16;
        color[who].Content = Group(swatches[who], new TextBlock { Text = "Ink" });
        string modifier = who == 0 ? "Ctrl+" : "Ctrl+Shift+";
        back[who] = IconButton("\uE7A7", $"Undo {name}’s mark ({modifier}Z)");
        forward[who] = IconButton("\uE7A6", $"Redo {name}’s mark ({modifier}Y)");
        back[who].IsEnabled = forward[who].IsEnabled = false;
        AutomationProperties.SetName(color[who], $"Cycle {name}’s ink color");
        foreach (var (button, action) in new[] { (color[who], "color"), (back[who], "undo"), (forward[who], "redo") })
            button.Click += async (_, _) => await GuardAsync(() => Control(who, action));
        foreach (var button in new[] { color[who], thinner[who], thicker[who] })
            button.Padding = new(7, 5, 7, 5);
        row.Children.Add(color[who]);
        row.Children.Add(Group(thinner[who], width[who], thicker[who]));
        row.Children.Add(Group(back[who], forward[who]));
        var strip = RustyUi.Inset(row);
        strip.Padding = new(8, 5, 8, 5);
        return strip;
    }

    private void ShowToolHint()
    {
        if (mice != null || board == null) return;
        int who = author[1].IsChecked == true ? 1 : 0;
        int tool = currentTool[who];
        status.Text = $"{Names[who]} · {Tools[tool]}   {ToolHints[tool]}";
    }

    private void ShowAuthors()
    {
        if (board == null) return;
        for (int who = 0; who < Names.Length; who++)
        {
            toolNames[who].Text = Tools[currentTool[who]];
            strokeWidths[who].Text = double.IsFinite(width[who].Value) ? $"{width[who].Value:0.##} px" : "—";
            markCounts[who].Text = board.Layers.Count(layer => layer.Who == who).ToString("N0");
        }
    }

    private Grid AuthorRow(int who) => RustyUi.Cells((AuthorLabel(who), 1), (toolNames[who], 1),
        (strokeWidths[who], 1), (markCounts[who], 1));

    private static Grid Shortcut(string action, string input) =>
        RustyUi.Cells((Note(action), 1.1), (new TextBlock { Text = input, TextWrapping = TextWrapping.Wrap }, 1));

    private Border BoardFiles()
    {
        var authors = new StackPanel
        {
            Spacing = 6, Children =
            {
                RustyUi.Cells((Caption("Author"), 1), (Caption("Tool"), 1),
                    (RustyUi.Cell("Width", true, true), 1), (RustyUi.Cell("Marks", true, true), 1)),
                AuthorRow(0), AuthorRow(1)
            }
        };
        return Card(new StackPanel
        {
            Spacing = 12, Children =
            {
                Heading("Current board"), count, RustyUi.Inset(authors),
                RustyUi.Toolbar(ActionButton("Open", Open), ActionButton("Save project as", () => Save(true)),
                    ActionButton("Export PNG", () => Save(false))),
                Note("Open a .duo project or annotate a PNG, JPEG, BMP or WebP image. Save as .duo to keep both authors’ marks editable. PNG exports a single image.")
            }
        });
    }

    private Border BoardSizes()
    {
        var wide = new NumberBox { Header = "Width (px)", Minimum = 1, Maximum = 8192, Value = 1600 };
        var high = new NumberBox { Header = "Height (px)", Minimum = 1, Maximum = 8192, Value = 900 };
        var presets = new[] { Preset(1600, 900), Preset(1920, 1080), Preset(1200, 1200), Preset(1080, 1440) };
        foreach (var button in presets) button.HorizontalAlignment = HorizontalAlignment.Stretch;
        var create = ActionButton("Create custom board", () => NewBoard(checked((int)wide.Value), checked((int)high.Value)), true);
        var size = Note("");
        void CheckSize()
        {
            double pixels = wide.Value * high.Value;
            create.IsEnabled = pixels is >= 1 and <= 24_000_000 && wide.Value % 1 == 0 && high.Value % 1 == 0;
            size.Text = create.IsEnabled ? $"{pixels:N0} pixels" : "Use whole numbers up to 8,192 px per side and 24 megapixels total.";
        }
        wide.ValueChanged += (_, _) => CheckSize();
        high.ValueChanged += (_, _) => CheckSize();
        CheckSize();
        return Card(new StackPanel
        {
            Spacing = 10, Children =
            {
                Heading("New whiteboard"),
                Note("Start a blank board with a preset or enter a custom size."),
                RustyUi.Tiles(presets, 132, 2), RustyUi.Cells((wide, 1), (high, 1)), size, create
            }
        });
    }

    private FrameworkElement Boards()
    {
        var speed = RustyUi.Cell($"{sensitivity.Value:0.00}×", true);
        AutomationProperties.SetName(sensitivity, "Mouse sensitivity");
        sensitivity.ValueChanged += (_, e) => speed.Text = $"{e.NewValue:0.00}×";
        var together = Card(new StackPanel
        {
            Spacing = 10, Children =
            {
                Heading("Draw together"),
                Note("Select A or B for a mouse, pen or finger. A second touch uses the other author."),
                Label("Two physical mice"),
                Note("Choose each author’s tool, then start pairing. Click A’s mouse first, then B’s. These clicks won’t draw."),
                RustyUi.Cells((Caption("Mouse sensitivity"), 2), (speed, 1)), sensitivity,
                RustyUi.Toolbar(ActionButton("Start pairing (F6)", StartPairing, true),
                    ActionButton("Reset speed", () => { sensitivity.Value = 1; return Task.CompletedTask; })),
                Note("Esc or F6 releases the pointer. Leaving Duo clears both bindings.")
            }
        });
        var controls = Card(new StackPanel
        {
            Spacing = 9, Children =
            {
                Heading("Paired mouse controls"),
                Shortcut("Cycle tools", "Right-click"), Shortcut("Adjust width", "Mouse wheel"),
                Shortcut("Undo own mark", "Middle-click"),
                Heading("Keyboard shortcuts"),
                Shortcut("Undo / redo A", "Ctrl+Z / Ctrl+Y"), Shortcut("Undo / redo B", "Ctrl+Shift+Z / Ctrl+Shift+Y"),
                Shortcut("New / open", "Ctrl+N / Ctrl+O"), Shortcut("Save / export", "Ctrl+S / Ctrl+E")
            }
        });
        return new ScrollViewer { Content = new StackPanel
        {
            Spacing = 12,
            Children = { RustyUi.Pair(BoardFiles(), together, 700), RustyUi.Pair(BoardSizes(), controls, 700) }
        } };
    }

    private bool Ready()
    {
        if (loading || pending > 0 || drawing.Any(d => d != null))
        {
            Notify("Finish both gestures and wait for the current command.");
            return false;
        }
        Pause();
        return true;
    }

    private async Task<bool> Discard() => board?.Dirty != true || await ConfirmAsync("Discard unsaved marks?",
        "Save a .duo project to keep both authors’ edits.", "Discard");

    private async Task Open()
    {
        if (Ready() && await OpenFileAsync(".duo", ".png", ".jpg", ".jpeg", ".bmp", ".webp") is string path)
            await ReviewBoard([path]);
    }

    private async Task Save(bool project)
    {
        if (!Ready() || board == null) return;
        if (await SaveFileAsync(System.IO.Path.GetFileNameWithoutExtension(board.Name), project ? ".duo" : ".png") is not string path) return;
        if (!LocalInputPaths([path])) throw new InvalidOperationException("Choose a file on a local drive.");
        bool replace = File.Exists(path);
        if (replace && new FileInfo(path).Length > 0 && !await ConfirmAsync("Replace existing file?", path, "Replace")) return;
        await Load(new { op = "save", path, project, replace }, false);
        Notify(project ? "Editable board saved." : "PNG exported. Save a .duo project to keep editable marks.", InfoBarSeverity.Success);
    }

    private async Task Load(object request, bool replacePicture = true)
    {
        loading = progress.IsActive = true;
        try { await Send(request, replacePicture); }
        finally { loading = progress.IsActive = false; }
    }

    private async Task OpenPicture(string[] paths)
    {
        loading = progress.IsActive = true;
        bool staged = false;
        try
        {
            var metadata = await CallAsync(new { op = "prepare", paths });
            staged = true;
            var image = metadata.Deserialize<Picture>(options) ?? throw new InvalidOperationException("No picture returned.");
            if (!await Discard()) return;
            // Keep the current board until every full-resolution strip is ready.
            var bitmap = new WriteableBitmap(image.Width, image.Height);
            using (var stream = bitmap.PixelBuffer.AsStream())
            {
                for (int first = 0; first < image.Height; first += image.Rows)
                {
                    int rows = Math.Min(image.Rows, image.Height - first);
                    var pixels = (await CallAsync(new { op = "picture", first, rows })).GetBytesFromBase64();
                    if (pixels.Length != rows * image.Width * 4) throw new InvalidDataException("Incomplete picture data.");
                    stream.Write(pixels);
                }
            }
            bitmap.Invalidate();
            await Send(new { op = "open", discard = true }, true, bitmap, image.Transparent);
            staged = false;
        }
        finally
        {
            try { if (staged) await CallAsync(new { op = "cancel_open" }); }
            finally { loading = progress.IsActive = false; }
        }
        GoTo(0);
    }

    private async Task Send(object request, bool replacePicture = false, WriteableBitmap? picture = null, bool hasAlpha = false)
    {
        pending++;
        try
        {
            var data = (await CallAsync(request)).Deserialize<Board>(options) ?? throw new InvalidOperationException("No board returned.");
            if (replacePicture)
            {
                transparent = hasAlpha;
                backdrop.Source = picture;
                sheet.Width = data.Width;
                sheet.Height = data.Height;
                sheet.Clip = new RectangleGeometry { Rect = new(0, 0, data.Width, data.Height) };
            }
            board = data;
            marks.Children.Clear();
            foreach (var layer in data.Layers)
                Draw(marks, layer.Mark.Shape, layer.Mark.Width, layer.Mark.Rgb, layer.Mark.Points);
            for (int i = 0; i < 2; i++)
            {
                var player = data.Players[i];
                swatches[i].Fill = Brush(player.Ink);
                var ink = $"#{player.Ink[0]:X2}{player.Ink[1]:X2}{player.Ink[2]:X2}";
                ToolTipService.SetToolTip(color[i], $"Cycle {Names[i]}’s ink shade • {ink}");
                AutomationProperties.SetName(color[i], $"Cycle {Names[i]}’s ink color, currently {ink}");
                back[i].IsEnabled = player.Undo;
                forward[i].IsEnabled = player.Redo;
            }
            if (replacePicture) RefreshPaper(); else ShowSelections();
            count.Text = boardInfo.Text = $"{(data.Dirty ? "● " : "")}{data.Name}   ·   {data.Width} × {data.Height} px   ·   {data.Layers.Length:N0} marks";
            if (hostIndex == 1) ShowAuthors();
            ShowToolHint();
        }
        finally { pending--; }
    }

    private Task Control(int who, string action) =>
        loading || drawing[who] != null ? Task.CompletedTask : Send(new { op = "control", who, action });

    private static SolidColorBrush Brush(int[] rgb) => new(Windows.UI.Color.FromArgb(255, (byte)rgb[0], (byte)rgb[1], (byte)rgb[2]));
    private static void Put(Canvas target, FrameworkElement element, double x, double y)
    {
        Canvas.SetLeft(element, x);
        Canvas.SetTop(element, y);
        target.Children.Add(element);
    }

    private static void Draw(Canvas target, string shape, double size, int[] rgb, IReadOnlyList<double[]> points)
    {
        var brush = Brush(rgb);
        double x = points[0][0], y = points[0][1], x2 = points[^1][0], y2 = points[^1][1];
        if (points.Count == 1)
        {
            Put(target, new Ellipse { Width = size, Height = size, Fill = brush }, x - size / 2, y - size / 2);
            return;
        }
        var path = new Polyline
        {
            Stroke = brush, StrokeThickness = size, StrokeLineJoin = PenLineJoin.Round,
            StrokeStartLineCap = PenLineCap.Round, StrokeEndLineCap = PenLineCap.Round, Points = new()
        };
        if (shape == "Box")
        {
            path.Points = new PointCollection { new(x, y), new(x2, y), new(x2, y2), new(x, y2), new(x, y) };
        }
        else if (shape == "Arrow")
        {
            double dx = x - x2, dy = y - y2, length = Math.Sqrt(dx * dx + dy * dy);
            double head = length == 0 ? 0 : Math.Min(0.5, Math.Max(10, size * 4) / length);
            dx *= head;
            dy *= head;
            path.Points = new PointCollection
            {
                new(x, y), new(x2, y2), new(x2 + dx - dy * 0.55, y2 + dy + dx * 0.55),
                new(x2, y2), new(x2 + dx + dy * 0.55, y2 + dy - dx * 0.55)
            };
        }
        else foreach (var p in points) path.Points.Add(new(p[0], p[1]));
        target.Children.Add(path);
    }

    private double BoardScale => Math.Max(0.001, Math.Min(drawingArea.ActualWidth / sheet.Width, drawingArea.ActualHeight / sheet.Height));

    private Point Project(double x, double y) => new(
        drawingArea.ActualWidth / 2 + (x - sheet.Width / 2) * BoardScale,
        drawingArea.ActualHeight / 2 + (y - sheet.Height / 2) * BoardScale);

    private void RefreshPaper()
    {
        checker.Data = null;
        ShowSelections();
        if (!transparent || board == null || drawingArea.ActualWidth < 1 || drawingArea.ActualHeight < 1) return;
        double step = 20 / BoardScale;
        var squares = new GeometryGroup();
        for (int row = 0; row * step < sheet.Height; row++)
            for (double x = (row % 2) * step; x < sheet.Width; x += 2 * step)
                squares.Children.Add(new RectangleGeometry { Rect = new(x, row * step, step, step) });
        checker.Data = squares;
    }

    private void ShowSelections()
    {
        review.Children.Clear();
        if (board == null || drawingArea.ActualWidth < 1 || drawingArea.ActualHeight < 1) return;
        for (int who = 0; who < 2; who++)
            if (drawing[who]?.Tool != "Select" && board.Players[who].Selection is Pick pick)
                Highlight(review, who, pick.Rect, pick.Owner);
    }

    private void Highlight(Canvas target, int who, double[] r, int? owner)
    {
        Point from = Project(Math.Max(0, r[0]), Math.Max(0, r[1]));
        Point to = Project(Math.Min(sheet.Width, r[0] + r[2]), Math.Min(sheet.Height, r[1] + r[3]));
        Put(target, new Rectangle
        {
            Stroke = Badges[who], StrokeThickness = 2, Width = Math.Max(1, to.X - from.X), Height = Math.Max(1, to.Y - from.Y),
            Fill = new SolidColorBrush(Windows.UI.Color.FromArgb(30, 72, 130, 210))
        }, from.X, from.Y);
        string label = owner is int author ? $"Ink by {Names[author]}" : $"{r[2]:0} × {r[3]:0} px";
        Put(target, new Border
        {
            Background = Badges[who], CornerRadius = new(5), Padding = new(8, 3, 8, 3),
            Child = new TextBlock { Text = $"{Names[who]}: {label}", FontSize = 13, Foreground = new SolidColorBrush(Colors.White) }
        }, Math.Max(0, Math.Min(from.X, drawingArea.ActualWidth - 148)), Math.Max(0, from.Y - 28));
    }

    private Point Clamp(Point p) => new(Math.Clamp(p.X, 0, sheet.Width), Math.Clamp(p.Y, 0, sheet.Height));

    private void StartContact(object sender, PointerRoutedEventArgs e)
    {
        if (mice != null || loading || board == null) return;
        var at = e.GetCurrentPoint(surface);
        if (at.Properties.IsRightButtonPressed || at.Properties.IsMiddleButtonPressed) return;
        boardFocus.Focus(FocusState.Pointer);
        int who = author[1].IsChecked == true ? 1 : 0;
        if (drawing[who] != null) who = 1 - who;
        if (drawing[who] != null || !surface.CapturePointer(e.Pointer)) return;
        contacts[e.Pointer.PointerId] = who;
        Begin(who, Clamp(at.Position));
        e.Handled = true;
    }

    private void MoveContact(object sender, PointerRoutedEventArgs e)
    {
        if (contacts.TryGetValue(e.Pointer.PointerId, out int who)) Extend(who, Clamp(e.GetCurrentPoint(surface).Position));
    }

    private void EndContact(object sender, PointerRoutedEventArgs e)
    {
        if (!contacts.Remove(e.Pointer.PointerId, out int who)) return;
        End(who, Clamp(e.GetCurrentPoint(surface).Position));
        surface.ReleasePointerCapture(e.Pointer);
    }

    private void LostContact(object sender, PointerRoutedEventArgs e)
    {
        if (contacts.Remove(e.Pointer.PointerId, out int who)) Cancel(who);
    }

    private void Begin(int who, Point point)
    {
        if (drawing[who] != null || board == null) return;
        if (!double.IsFinite(width[who].Value)) { Notify("Choose a pen width from 1 to 48."); return; }
        drawing[who] = new Gesture(Tools[currentTool[who]], width[who].Value, board.Players[who].Ink, []);
        if (Tools[currentTool[who]] == "Select") ShowSelections();
        Extend(who, point);
    }

    private void Extend(int who, Point point)
    {
        if (drawing[who] is not Gesture g) return;
        var points = g.Points;
        if (points.Count > 0 && points[^1][0] == point.X && points[^1][1] == point.Y) return;
        if (g.Tool != "Pen" && points.Count > 1) points.RemoveAt(1);
        if (points.Count >= 65536) return;
        points.Add([point.X, point.Y]);
        var layer = g.Tool is "Select" or "Point" ? pointing[who] : live[who];
        if (g.Tool == "Pen" && points.Count > 2 && layer.Children[0] is Polyline line)
        {
            line.Points.Add(point);
            return;
        }
        layer.Children.Clear();
        if (g.Tool == "Select")
        {
            double x = points[0][0], y = points[0][1];
            Highlight(layer, who, [Math.Min(x, point.X), Math.Min(y, point.Y), Math.Abs(x - point.X), Math.Abs(y - point.Y)], null);
        }
        else if (g.Tool == "Point")
        {
            var center = Project(point.X, point.Y);
            Put(layer, new Ellipse { Width = 66, Height = 66, Stroke = Badges[who], StrokeThickness = 3, Fill = Badges[who], Opacity = 0.5 }, center.X - 33, center.Y - 33);
        }
        else Draw(layer, g.Tool, g.Width, g.Rgb, points);
    }

    private void Cancel(int who)
    {
        bool selection = drawing[who]?.Tool == "Select";
        drawing[who] = null;
        live[who].Children.Clear();
        pointing[who].Children.Clear();
        if (selection) ShowSelections();
    }

    private async void End(int who, Point point)
    {
        if (drawing[who] is not Gesture g) return;
        Extend(who, point);
        Cancel(who);
        if (g.Tool != "Point")
            await GuardAsync(() => Send(new
            {
                op = "stroke", who, tool = g.Tool, width = g.Width, points = g.Points,
                scale = BoardScale
            }));
    }

    private async Task Pair()
    {
        if (mice != null) { Pause(); return; }
        if (!Ready() || board == null || !await ConfirmAsync("Pair two mice in Duo?",
            "The system pointer stays inside Duo while paired. Click once on each mouse, A then B. Esc or F6 releases the pointer. Losing focus stops pairing. No device IDs are saved.", "Start pairing")) return;
        if (hostIndex != 0 || loading || board == null) return;
        mice = new DuoMouse(Hwnd, Raw, Disconnect, message => { Pause(); status.Text = message; });
        pairing.Content = "Pause (Esc)";
        status.Text = "Click A’s mouse once. This click won’t draw.   •   Esc to pause";
    }

    private void Raw(DuoMouse.Motion input)
    {
        if (mice == null || loading || board == null) return;
        int who = Array.IndexOf(devices, input.Device);
        bool down = (input.Buttons & 1) != 0;
        if (who < 0)
        {
            if (!down || (who = Array.IndexOf(devices, (nint)0)) < 0) return;
            devices[who] = input.Device;
            positions[who] = surface.TransformToVisual(Root).TransformPoint(new(sheet.Width * (who == 0 ? 0.32 : 0.68), sheet.Height * 0.5));
            status.Text = devices[1] == 0 ? "A paired. Click a different mouse for B.   •   Esc to pause"
                : "Paired   •   Right-click: tool   •   Wheel: width   •   Middle: undo   •   Esc: pause";
            CursorAt(who);
            return;
        }
        double step = sensitivity.Value / Root.XamlRoot.RasterizationScale;
        var last = positions[who];
        var pos = input.Absolute
            ? new Point(input.X * Root.ActualWidth / 65535, input.Y * Root.ActualHeight / 65535)
            : new Point(last.X + input.X * step, last.Y + input.Y * step);
        pos = positions[who] = new(Math.Clamp(pos.X, 0, Root.ActualWidth), Math.Clamp(pos.Y, 0, Root.ActualHeight));
        var local = Root.TransformToVisual(surface).TransformPoint(pos);
        var p = Clamp(local);
        if ((input.Buttons & 4) != 0)
        {
            Choose(who, (currentTool[who] + 1) % Tools.Length);
            CursorAt(who);
            return;
        }
        if ((input.Buttons & 16) != 0)
        {
            if (drawing[who] != null) Cancel(who);
            else RequestControl(who, "undo");
            CursorAt(who);
            return;
        }
        if (input.Wheel != 0) Adjust(who, input.Wheel);
        if (down && Hit(pairing, pos)) { Pause(); return; }
        if (down && HitTools(who, pos)) { CursorAt(who); return; }
        if (down && local == p) Begin(who, p);
        else Extend(who, p);
        if ((input.Buttons & 2) != 0) End(who, p);
        CursorAt(who);
    }

    private void CursorAt(int who)
    {
        var p = positions[who];
        var layer = cursors[who];
        if (layer.Children.Count == 0)
        {
            layer.Children.Add(new Polygon
            {
                Points = new PointCollection { new(0, 0), new(11, 35), new(18, 20), new(34, 16) },
                Fill = Badges[who], Stroke = new SolidColorBrush(Colors.White), StrokeThickness = 2
            });
            layer.Children.Add(new Border
            {
                Background = Badges[who], Padding = new(6, 2, 6, 2), CornerRadius = new(6),
                Child = new TextBlock { Foreground = new SolidColorBrush(Colors.White), FontSize = 14 }
            });
        }
        var label = (Border)layer.Children[1];
        if (label.Tag is not int previous || previous != currentTool[who])
        {
            label.Tag = currentTool[who];
            ((TextBlock)label.Child).Text = $"{Names[who]} • {Tools[currentTool[who]]}";
        }
        Canvas.SetLeft(layer.Children[0], p.X);
        Canvas.SetTop(layer.Children[0], p.Y);
        Canvas.SetLeft(label, p.X + 134 > Root.ActualWidth ? p.X - 112 : p.X + 20);
        Canvas.SetTop(label, p.Y + 60 > Root.ActualHeight ? p.Y - 36 : p.Y + 24);
    }

    private void Pause()
    {
        mice?.Dispose();
        mice = null;
        contacts.Clear();
        surface.ReleasePointerCaptures();
        for (int i = 0; i < 2; i++)
        {
            devices[i] = 0;
            cursors[i].Children.Clear();
            Cancel(i);
        }
        pairing.Content = "Pair mice";
        ShowToolHint();
    }

    partial void OnPreviewClosed() => Pause();
}
