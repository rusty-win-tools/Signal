using System.Runtime.InteropServices.WindowsRuntime;
using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using Windows.ApplicationModel.DataTransfer;
using Windows.System;
using Windows.UI;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private readonly TextBlock state = Label("Off"), selectionLabel = Wrap("No region selected.");
    private readonly TextBlock reminder = Wrap(""), sampleLabel = Label(""), sampleDetail = Hint("");
    private readonly TextBlock sampleNumber = RustyUi.Cell("", true, true), previewHint = Hint("");
    private readonly StackPanel emptyPreview = new() { Spacing = 10, VerticalAlignment = VerticalAlignment.Center };
    private readonly StackPanel sampleInfo = new() { Spacing = 5 };
    private readonly Border recognized = new();
    private readonly TextBlock observation = Wrap(""), words = new() { TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true };
    private readonly Button pick = new() { Content = "Pick region" };
    private readonly Button start = new() { Content = "Start watch", Style = StyleFor("AccentButtonStyle") };
    private readonly Button once = new() { Content = "Preview once" }, pause = new() { Content = "Pause watch" };
    private readonly Button backToWatch = new() { Content = "Back to watch" };
    private readonly Button latestAlert = new() { HorizontalAlignment = HorizontalAlignment.Stretch,
        HorizontalContentAlignment = HorizontalAlignment.Stretch, Visibility = Visibility.Collapsed };
    private readonly Button copyWords = new() { Content = "Copy recognized text", Visibility = Visibility.Collapsed };
    private readonly Button forget = new() { Content = "Forget watch & readings…" };
    private readonly CheckBox consent = new() { Content = Wrap("Allow local capture of this region for this session"),
        HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch };
    private readonly ComboBox mode = new() { HorizontalAlignment = HorizontalAlignment.Stretch };
    private readonly NumberBox changed = Number("Changed area (%)", 0.1, 100, 3, 0.1);
    private readonly TextBox phrase = new() { Header = "Phrase to find", PlaceholderText = "e.g. Add to cart",
        MaxLength = 256, IsSpellCheckEnabled = false, IsTextPredictionEnabled = false };
    private readonly NumberBox limit = Number("Strictly below", -1e12, 1e12, 500, 0.5);
    private readonly NumberBox tolerance = Number("Tolerance", 0, 150, 32);
    private readonly NumberBox coverage = Number("Area (%)", 0.1, 100, 20, 0.1);
    private readonly ColorPicker picker = new() { IsAlphaEnabled = false };
    private readonly Button swatch = new() { HorizontalAlignment = HorizontalAlignment.Stretch };
    private readonly StackPanel colorPanel = new() { Spacing = 8 };
    private readonly ComboBox language = new() { HorizontalAlignment = HorizontalAlignment.Stretch };
    private readonly StackPanel languages = new() { Spacing = 6 };
    private readonly TextBlock languageHelp = Hint("");
    private readonly TextBlock ruleHelp = Hint("");
    private readonly NumberBox interval = Number("Interval (s)", 1, 300, 2);
    private readonly NumberBox confirmations = Number("Confirmations", 1, 10, 2);
    private readonly NumberBox cooldown = Number("Cooldown (s)", 0, 3600, 15);
    private readonly CheckBox minimize = new() { Content = "Minimize on start", IsChecked = true };
    private readonly CheckBox sound = new() { Content = "Play Windows alert sound", IsChecked = true };
    private readonly ContentControl ruleControls = new() { HorizontalContentAlignment = HorizontalAlignment.Stretch };
    private readonly ContentControl timingControls = new() { HorizontalContentAlignment = HorizontalAlignment.Stretch };
    private readonly Image picture = new() { Stretch = Stretch.Fill };
    private readonly Viewbox crop = new() { Stretch = Stretch.Uniform, MaxHeight = 280 };
    private readonly NumberBox pixelX = Number("Column", 1, 1, 1), pixelY = Number("Row", 1, 1, 1);
    private readonly Expander pixelChooser = new()
    {
        Header = "Sample by pixel", HorizontalAlignment = HorizontalAlignment.Stretch,
        HorizontalContentAlignment = HorizontalAlignment.Stretch, Visibility = Visibility.Collapsed
    };
    private readonly StackPanel history = new() { Spacing = 10 };
    private readonly DispatcherTimer polling = new() { Interval = TimeSpan.FromMilliseconds(300) };
    private readonly ProgressBar waiting = new() { IsIndeterminate = true };
    private bool active, previewing, busy, pollingNow, paused, stopping, allowed, selected, covered, hotkey;
    private bool loadingLanguages, hasLanguages;
    private bool NeedsOcr => mode.SelectedIndex is 1 or 2 or 3 or 5;
    private int page, revision;
    private ulong selection;

    private static TextBlock Wrap(string text) => new() { Text = text, TextWrapping = TextWrapping.Wrap };
    private static TextBlock Hint(string text)
    {
        var hint = Caption(text);
        hint.TextWrapping = TextWrapping.Wrap;
        return hint;
    }

    private static NumberBox Number(string header, double min, double max, double initial, double step = 1) => new()
    {
        Header = header, Minimum = min, Maximum = max, Value = initial, SmallChange = step,
        SpinButtonPlacementMode = NumberBoxSpinButtonPlacementMode.Compact, HorizontalAlignment = HorizontalAlignment.Stretch
    };

    private void BuildPages()
    {
        BuildShortcutHelp();
        var header = RustyUi.Toolbar(new Border { MinHeight = 32, Child = state }, backToWatch, once, start, pause);
        ToolTipService.SetToolTip(pick, "Drag a rectangle on one display (Ctrl+R)");
        ToolTipService.SetToolTip(start, "Start an approved watch (Ctrl+Enter)");
        ToolTipService.SetToolTip(once, "Take a single sample, then restore Signal. No alerts.");
        AutomationProperties.SetName(latestAlert, "View alert history");
        backToWatch.Click += (_, _) => GoTo(0);
        latestAlert.Click += (_, _) => GoTo(1);
        copyWords.Click += async (_, _) => await GuardAsync(() => CopyAsync(words.Text));
        forget.Click += async (_, _) => await GuardAsync(ForgetAsync);
        pick.Click += async (_, _) => await GuardAsync(PickAsync);
        consent.Click += async (_, _) => await GuardAsync(ConsentAsync);
        once.Click += async (_, _) => await GuardAsync(() => StartAsync(true));
        start.Click += async (_, _) => await GuardAsync(() => StartAsync(false));
        pause.Click += async (_, _) => await GuardAsync(PauseAsync);
        AddPage("Watch", "\uE7C8", WatchPage(), () => ShowPage(0), header);
        AddPage("Alerts", "\uE7F4", new ScrollViewer { Content = history }, () => ShowPage(1), header);
        AddPage("Privacy", "\uE72E", PrivacyPage(), () => ShowPage(2), header);
        AddAccelerator(VirtualKey.R, VirtualKeyModifiers.Control, async () =>
        {
            if (page == 0 && pick.IsEnabled) await GuardAsync(PickAsync);
        });
        AddAccelerator(VirtualKey.Enter, VirtualKeyModifiers.Control, async () =>
        {
            if (page == 0 && start.IsEnabled) await GuardAsync(() => StartAsync(false));
        });
        polling.Tick += async (_, _) =>
        {
            if (pollingNow || busy) return;
            pollingNow = true;
            int version = revision;
            try
            {
                await GuardAsync(async () =>
                {
                    var data = await CallAsync(new { op = "status" });
                    if (version == revision) Apply(data);
                    // A pause can supersede a poll after it drained the worker's alert queue.
                    else if (data.GetProperty("state").GetProperty("selection").GetUInt64() == selection
                        && data.TryGetProperty("alerts", out var alerts)) ShowAlerts(alerts);
                });
            }
            finally { pollingNow = false; }
        };
        CanClosePreviewAsync = async () =>
        {
            if (busy) return false;
            if (active) await CallAsync(new { op = "pause" });
            return true;
        };
        ResetControls();
    }

    private void BuildShortcutHelp()
    {
        var button = IconButton("\uE765", "Keyboard shortcuts (F1)");
        button.Margin = new(6);
        button.Flyout = new Flyout { Content = new ScrollViewer { Content = ShortcutGuide(), MaxHeight = 380 } };
        Navigation.PaneFooter = button;
        AddAccelerator(VirtualKey.F1, VirtualKeyModifiers.None, () => button.Flyout.ShowAt(button));
    }

    private static FrameworkElement ShortcutGuide()
    {
        var keys = new StackPanel { Spacing = 8, Children = { Heading("Keyboard shortcuts") } };
        foreach (var (chord, description) in new[] {
            ("Ctrl+1–3", "Switch pages"), ("Ctrl+R", "Pick a region in Watch"), ("Esc", "Cancel selection"),
            ("Ctrl+Enter", "Start an approved watch"), ("Ctrl+Alt+P", "Pause from other apps when available"),
            ("Ctrl+B", "Toggle navigation"), ("Ctrl+Alt+J", "Worksets and guide") })
        {
            var command = Wrap(description);
            command.VerticalAlignment = VerticalAlignment.Center;
            keys.Children.Add(RustyUi.Cells((RustyUi.Badge(chord), 1), (command, 2)));
        }
        return keys;
    }

    private Task ShowPage(int index)
    {
        page = index;
        Refresh();
        return Task.CompletedTask;
    }

    private FrameworkElement WatchPage()
    {
        selectionLabel.FontWeight = Microsoft.UI.Text.FontWeights.SemiBold;
        var region = Card(new StackPanel { Spacing = 10, Children = {
            Row(Heading("Screen region"), new Grid(), pick), selectionLabel,
            Hint("Drag on one display, 4 × 4 pixels to 16 MP. Esc or right-click cancels without changing the region. Picking reads no pixels."),
            consent, Hint("Only Preview and Start read pixels. Anything covering this fixed region can appear in the reading."), reminder } });
        ruleControls.Content = Rules();
        timingControls.Content = Card(new StackPanel { Spacing = 10, Children = {
            Heading("Timing & alerts"), RustyUi.Tiles(new[] { interval, confirmations, cooldown }, 116, 3),
            Hint("Checks wait for the interval after each reading. Confirm with consecutive matches and let the condition clear to rearm."),
            RustyUi.Toolbar(minimize, sound) } });
        var setup = new StackPanel { Spacing = 12, Children = { region, ruleControls } };
        var readings = new StackPanel { Spacing = 12, Children = { ReadingPane(), latestAlert, timingControls } };
        var page = new ScrollViewer { Content = RustyUi.Pair(setup, readings, 692, .92) };
        page.SizeChanged += (_, e) => crop.MaxHeight = Math.Clamp(e.NewSize.Height * .42, 170, 340);
        return page;
    }

    private FrameworkElement ReadingPane()
    {
        crop.Child = picture;
        picture.Tapped += (_, e) =>
        {
            if (busy || active || mode.SelectedIndex != 4 || picture.Source is not WriteableBitmap image) return;
            var at = e.GetPosition(picture);
            pixelX.Value = Math.Clamp((int)at.X + 1, 1, image.PixelWidth);
            pixelY.Value = Math.Clamp((int)at.Y + 1, 1, image.PixelHeight);
            SampleColor();
        };
        pixelChooser.Content = new StackPanel { Spacing = 8, Children = {
            Hint("Count from the top left of this preview, starting at 1."),
            RustyUi.Tiles(new[] { pixelX, pixelY }, 104, 2),
            ActionButton("Use pixel color", () => { SampleColor(); return Task.CompletedTask; }) } };
        AutomationProperties.SetName(picture, "Latest approved region. Click a pixel to pick its color when paused.");
        AutomationProperties.SetName(waiting, "Waiting for a region reading");
        previewHint.TextAlignment = TextAlignment.Center;
        emptyPreview.Children.Add(new FontIcon { Glyph = "\uE7C8", FontSize = 24 });
        emptyPreview.Children.Add(previewHint);
        var preview = RustyUi.Inset(new Grid { MinHeight = 115, Children = { emptyPreview, crop } });
        var text = new ScrollViewer { Content = words, MaxHeight = 152 };
        AutomationProperties.SetName(text, "Recognized text");
        words.ContextFlyout = CopyMenu("Copy recognized text", () => words.Text);
        recognized.Child = RustyUi.Inset(new StackPanel { Spacing = 8, Children = { text, copyWords } });
        sampleLabel.TextWrapping = TextWrapping.Wrap;
        sampleLabel.TextTrimming = TextTrimming.None;
        sampleInfo.Children.Add(sampleLabel);
        sampleInfo.Children.Add(observation);
        sampleInfo.Children.Add(sampleDetail);
        return Card(new StackPanel { Spacing = 10, Children = {
            Row(Heading("Latest reading"), new Grid(), sampleNumber), waiting, preview, pixelChooser, sampleInfo, recognized } });
    }

    private void SampleColor()
    {
        if (!allowed || busy || active || mode.SelectedIndex != 4 || picture.Source is not WriteableBitmap image) return;
        int x = Whole(pixelX) - 1, y = Whole(pixelY) - 1;
        using var buffer = image.PixelBuffer.AsStream();
        buffer.Position = 4L * (y * image.PixelWidth + x);
        Span<byte> bgra = stackalloc byte[4];
        buffer.ReadExactly(bgra);
        picker.Color = Color.FromArgb(255, bgra[2], bgra[1], bgra[0]);
        Notify($"Sampled #{bgra[2]:X2}{bgra[1]:X2}{bgra[0]:X2} from preview column {x + 1}, row {y + 1}.");
    }

    private MenuFlyout CopyMenu(string label, Func<string> text)
    {
        var item = new MenuFlyoutItem { Text = label, Icon = new SymbolIcon(Symbol.Copy) };
        item.Click += async (_, _) => await GuardAsync(() => CopyAsync(text()));
        return new MenuFlyout { Items = { item } };
    }

    private Task CopyAsync(string text)
    {
        if (!string.IsNullOrWhiteSpace(text))
        {
            var content = new DataPackage();
            content.SetText(text);
            if (!Clipboard.SetContentWithOptions(content, new ClipboardContentOptions { IsAllowedInHistory = false, IsRoamable = false }))
                throw new InvalidOperationException("The clipboard is unavailable. Try again.");
            Notify("Copied to the Windows clipboard.", InfoBarSeverity.Success);
        }
        return Task.CompletedTask;
    }

    private FrameworkElement Rules()
    {
        AutomationProperties.SetName(mode, "Alert rule");
        foreach (var rule in new[] { "Image changes", "Text changes", "Text appears", "Number falls below",
            "Color or button appears", "Progress completes" }) mode.Items.Add(rule);
        mode.SelectionChanged += async (_, _) =>
        {
            ShowRule();
            if (NeedsOcr && !hasLanguages && !loadingLanguages) await GuardAsync(LoadLanguagesAsync);
        };
        phrase.TextChanged += (_, _) => Refresh();
        picker.ColorChanged += (_, _) =>
        {
            var c = picker.Color;
            string label = $"Target color   #{c.R:X2}{c.G:X2}{c.B:X2}";
            swatch.Content = Row(new Border { CornerRadius = new(4), Width = 24, Height = 20, Background = new SolidColorBrush(c) },
                Wrap(label), new FontIcon { Glyph = "\uE70D", FontSize = 12 });
            AutomationProperties.SetName(swatch, label);
        };
        swatch.HorizontalContentAlignment = HorizontalAlignment.Stretch;
        swatch.Flyout = new Flyout { Content = new ScrollViewer { Content = picker, MaxHeight = 420 } };
        colorPanel.Children.Add(swatch);
        colorPanel.Children.Add(RustyUi.Tiles(new[] { tolerance, coverage }, 126, 2));
        language.Items.Add("Windows default");
        AutomationProperties.SetName(language, "Offline OCR language");
        languages.Children.Add(Label("Offline OCR"));
        languages.Children.Add(language);
        languages.Children.Add(languageHelp);
        languages.Children.Add(ActionButton("Refresh installed languages", LoadLanguagesAsync));
        return Card(new StackPanel { Spacing = 10, Children = { Heading("Alert when"), mode,
            changed, phrase, limit, colorPanel, ruleHelp, languages } });
    }

    private async Task LoadLanguagesAsync()
    {
        if (loadingLanguages || active) return;
        loadingLanguages = true;
        languageHelp.Text = "Checking installed OCR languages…";
        Refresh();
        try
        {
            var tags = await CallAsync(new { op = "languages" });
            string? old = language.SelectedItem as string;
            language.Items.Clear();
            language.Items.Add("Windows default");
            foreach (var tag in tags.EnumerateArray()) language.Items.Add(tag.GetString() ?? "");
            language.SelectedIndex = old == null ? 0 : Math.Max(0, language.Items.IndexOf(old));
            hasLanguages = language.Items.Count > 1;
            languageHelp.Text = hasLanguages ? $"{tags.GetArrayLength()} available offline. Check the preview for misread text."
                : "No offline OCR languages found. Install OCR in Windows language options, then refresh.";
        }
        catch (PreviewException e) when (!e.Disconnected)
        {
            hasLanguages = false;
            languageHelp.Text = e.Message;
        }
        finally { loadingLanguages = false; Refresh(); }
    }

    private void ShowRule()
    {
        int selectedMode = mode.SelectedIndex;
        changed.Visibility = ShowIf(selectedMode == 0);
        phrase.Visibility = ShowIf(selectedMode == 2);
        limit.Visibility = ShowIf(selectedMode == 3);
        colorPanel.Visibility = ShowIf(selectedMode == 4);
        languages.Visibility = ShowIf(NeedsOcr);
        ruleHelp.Text = selectedMode switch
        {
            0 => "Compare with the first image, then the last alert. Avoid clocks and animations.",
            1 => "Require repeated nonblank text changes. Case and spacing don’t matter.",
            2 => "Look for this phrase regardless of capitalization.",
            3 => "Select just one price or number. Readings with several numbers are ignored.",
            4 => "Choose a target or click a preview pixel while paused. For a progress bar try 98% fill.",
            _ => "Select a percentage reaching 100%, or a single Done, Complete, Completed or Finished label."
        };
        Refresh();
    }

    private FrameworkElement PrivacyPage()
    {
        var details = Card(new StackPanel { Spacing = 12, Children = {
            Heading("What Signal reads"),
            Wrap("The rectangle stays fixed. Moving a target does not move your selection. Covered or protected content may appear blank. Signal suspends reading when its own window overlaps the region."),
            Wrap("Only an approved preview or watch reads pixels. OCR uses installed Windows languages. Pausing keeps the last reading in memory. Resume starts with a fresh baseline."),
            Heading("Storage and notifications"),
            Wrap("Alerts request generic Windows notifications, not screenshots or recognized text. Windows may suppress or retain notifications. Only text you choose to copy goes to the clipboard."),
            Wrap("No upload, saved watch, automatic restart or background service. Closing Signal stops sampling.") } });
        var clear = Card(new StackPanel { Spacing = 8, Children = {
            Heading("Clear this session"),
            Hint("Forget pauses a running watch, then asks before removing the region, consent, rule, reading and alerts."), forget } });
        var controls = new StackPanel { Spacing = 12, Children = { Card(ShortcutGuide()), clear } };
        details.VerticalAlignment = VerticalAlignment.Top;
        return new ScrollViewer { Content = RustyUi.Pair(details, controls, 710, 1.14) };
    }

    private string PreviewPrompt()
    {
        if (stopping) return "Stopping capture…";
        if (covered) return "Move Signal away from the selected region.";
        if (active) return "Waiting for the first reading…";
        if (!selected) return "Pick a screen region to begin.";
        if (!allowed) return "Review the selected rectangle and allow local capture to preview it.";
        if (NeedsOcr && loadingLanguages) return "Checking installed OCR languages…";
        if (NeedsOcr && !hasLanguages) return "An offline OCR language is required for this rule.";
        if (mode.SelectedIndex == 2 && string.IsNullOrWhiteSpace(phrase.Text)) return "Enter a phrase to find.";
        return "Choose Preview once to check the crop. Signal minimizes briefly and won’t alert.";
    }

    private void Refresh()
    {
        bool idle = !active && !busy;
        bool ready = selected && allowed && idle && (!NeedsOcr || hasLanguages && !loadingLanguages)
            && (mode.SelectedIndex != 2 || !string.IsNullOrWhiteSpace(phrase.Text));
        pixelChooser.Visibility = ShowIf(idle && allowed && mode.SelectedIndex == 4 && picture.Source != null);
        ruleControls.IsEnabled = timingControls.IsEnabled = pick.IsEnabled = idle;
        language.IsEnabled = !loadingLanguages && hasLanguages;
        backToWatch.Visibility = ShowIf(!active && page != 0);
        forget.IsEnabled = !busy && (selected || latestAlert.Visibility == Visibility.Visible || phrase.Text.Length != 0);
        pick.Content = selected ? "Change" : "Pick region";
        consent.IsEnabled = !busy && selected && !stopping;
        start.IsEnabled = once.IsEnabled = ready;
        start.Content = paused ? "Resume watch" : "Start watch";
        start.Visibility = once.Visibility = ShowIf(!active && page == 0);
        pause.Visibility = ShowIf(active);
        pause.IsEnabled = active && !busy && !stopping;
        pause.Content = stopping ? "Stopping…" : previewing ? "Cancel" : "Pause watch";
        state.Text = active ? (stopping ? "Stopping" : covered ? "Obstructed" : previewing ? "Preview" :
            hotkey ? "Watching  ·  Ctrl+Alt+P to pause" : "Watching  ·  Use taskbar to pause") : paused ? "Paused" : "Off";
        Title = $"Rusty Signal  ·  {state.Text}";
        waiting.Visibility = ShowIf(busy || active && picture.Source == null);
        emptyPreview.Visibility = ShowIf(picture.Source == null);
        sampleInfo.Visibility = ShowIf(picture.Source != null);
        if (picture.Source == null) previewHint.Text = PreviewPrompt();
        reminder.Text = !active ? "" : covered ? "Capture suspended. Move Signal or minimize it." :
            previewing ? "Reading once without alerting…" : hotkey ? "Ctrl+Alt+P pauses from any app." :
            "Ctrl+Alt+P unavailable. Use the taskbar to reopen Signal and pause.";
        reminder.Visibility = ShowIf(reminder.Text.Length != 0);
    }

    private async Task TransitionAsync(Func<Task> work)
    {
        if (busy) return;
        busy = true;
        revision++;
        Refresh();
        try { await work(); }
        finally { busy = false; Refresh(); }
    }

    private Task PickAsync() => TransitionAsync(async () =>
    {
        if (active) return;
        var data = await CallAsync(new { op = "pick", hwnd = Hwnd.ToInt64(), host = Environment.ProcessId, confirmed = true });
        Apply(data);
        if (!data.GetProperty("picked").GetBoolean()) Notify("Selection cancelled.");
    });

    private Task ConsentAsync() => TransitionAsync(async () =>
    {
        bool allow = consent.IsChecked == true;
        if (!allow) ClearPreview();
        try { Apply(await CallAsync(new { op = "consent", selection, allow })); }
        finally { consent.IsChecked = allowed; }
    });

    private static double Value(NumberBox box)
    {
        if (double.IsFinite(box.Value) && box.Value >= box.Minimum && box.Value <= box.Maximum) return box.Value;
        throw new ArgumentException($"Check {box.Header}.");
    }

    private static int Whole(NumberBox box)
    {
        double n = Value(box);
        if (n != Math.Truncate(n)) throw new ArgumentException($"{box.Header} needs a whole number.");
        return (int)n;
    }

    private object Rule()
    {
        var c = picker.Color;
        return mode.SelectedIndex switch
        {
            0 => new { kind = "image", percent = Value(changed) },
            1 => new { kind = "text" },
            2 => new { kind = "contains", phrase = phrase.Text },
            3 => new { kind = "below", limit = Value(limit) },
            4 => new { kind = "color", rgb = new int[] { c.R, c.G, c.B }, tolerance = Whole(tolerance), percent = Value(coverage) },
            5 => new { kind = "complete" },
            _ => throw new ArgumentException("Choose an alert rule.")
        };
    }

    private Task StartAsync(bool previewOnly) => TransitionAsync(async () =>
    {
        if (active || !allowed || !selected) return;
        var options = new
        {
            rule = Rule(), language = language.SelectedIndex > 0 ? language.SelectedItem as string : "",
            interval = Whole(interval), confirmations = Whole(confirmations), cooldown = Whole(cooldown),
            minimize = minimize.IsChecked == true, sound = sound.IsChecked == true
        };
        var result = await CallAsync(new { op = "start", selection, once = previewOnly, options, confirmed = true });
        ClearPreview();
        Apply(result);
    });

    private Task PauseAsync() => TransitionAsync(async () => Apply(await CallAsync(new { op = "pause" })));

    private Task ForgetAsync() => TransitionAsync(async () =>
    {
        if (active) Apply(await CallAsync(new { op = "pause" }));
        if (!await ConfirmAsync("Forget this watch?",
            "Remove the selection, consent, rule, preview and all alert history? This cannot be undone.", "Forget watch")) return;
        Apply(await CallAsync(new { op = "forget", confirmed = true }));
        ResetControls();
        GoTo(0);
        Notify("Watch and readings cleared.");
    });

    private void ResetControls()
    {
        changed.Value = 3;
        phrase.Text = "";
        phrase.ClearUndoRedoHistory();
        limit.Value = 500;
        tolerance.Value = 32;
        coverage.Value = 20;
        picker.Color = Color.FromArgb(255, 40, 180, 95);
        mode.SelectedIndex = language.SelectedIndex = 0;
        interval.Value = confirmations.Value = 2;
        cooldown.Value = 15;
        minimize.IsChecked = sound.IsChecked = true;
        consent.IsChecked = false;
        ClearPreview();
        ClearHistory();
        Refresh();
    }

    private void ClearHistory()
    {
        latestAlert.Content = null;
        latestAlert.Visibility = Visibility.Collapsed;
        history.Children.Clear();
        history.Children.Add(RustyUi.Empty("\uE7F4", "No alerts this session",
            "Start a watch to receive alerts. They stay in memory until you forget the watch or close Signal."));
    }

    private void ClearPreview()
    {
        picture.Source = null;
        crop.Visibility = Visibility.Collapsed;
        pixelChooser.IsExpanded = false;
        pixelChooser.Visibility = Visibility.Collapsed;
        pixelX.Value = pixelY.Value = 1;
        pixelX.Maximum = pixelY.Maximum = 1;
        sampleLabel.Text = sampleDetail.Text = sampleNumber.Text = "";
        words.Text = observation.Text = "";
        recognized.Visibility = copyWords.Visibility = Visibility.Collapsed;
    }

    private void Apply(JsonElement data)
    {
        var status = data.GetProperty("state");
        active = status.GetProperty("active").GetBoolean();
        previewing = status.GetProperty("once").GetBoolean();
        paused = status.GetProperty("paused").GetBoolean();
        stopping = active && status.GetProperty("stopping").GetBoolean();
        covered = status.GetProperty("covered").GetBoolean();
        hotkey = status.GetProperty("hotkey").GetBoolean();
        selection = status.GetProperty("selection").GetUInt64();
        string? label = status.GetProperty("region").GetString();
        selected = label != null;
        selectionLabel.Text = label ?? "No region selected.";
        allowed = status.GetProperty("allowed").GetBoolean();
        consent.IsChecked = allowed;
        if (active && !polling.IsEnabled) polling.Start();
        if (!active) polling.Stop();
        if (!allowed) ClearPreview();
        else if (data.TryGetProperty("sample", out var sample)) ShowSample(sample);
        if (data.TryGetProperty("alerts", out var alerts)) ShowAlerts(alerts);
        if (data.TryGetProperty("error", out var error)) Notify(error.GetString() ?? "Watch stopped.", InfoBarSeverity.Error);
        Refresh();
    }

    private void ShowSample(JsonElement sample)
    {
        var dims = sample.GetProperty("size");
        int width = dims[0].GetInt32(), height = dims[1].GetInt32();
        byte[] pixels = sample.GetProperty("pixels").GetBytesFromBase64();
        if (width is < 1 or > 720 || height is < 1 or > 340 || pixels.Length != 4 * width * height)
            throw new InvalidDataException("The preview has invalid dimensions.");
        var bitmap = new WriteableBitmap(width, height);
        using (var buffer = bitmap.PixelBuffer.AsStream()) buffer.Write(pixels);
        bitmap.Invalidate();
        picture.Width = width;
        picture.Height = height;
        picture.Source = bitmap;
        pixelX.Maximum = width;
        pixelY.Maximum = height;
        pixelX.Value = (width + 1) / 2;
        pixelY.Value = (height + 1) / 2;
        pixelChooser.Header = $"Sample by pixel  ·  {width} × {height} preview";
        crop.Visibility = Visibility.Visible;
        sampleLabel.Text = sample.GetProperty("value").GetString();
        sampleNumber.Text = $"#{sample.GetProperty("count").GetUInt64():N0}";
        sampleDetail.Text = sample.GetProperty("clock").ToString();
        if (sample.GetProperty("language").GetString() is { Length: > 0 } tag) sampleDetail.Text += $"  ·  OCR: {tag}";
        observation.Text = sample.GetProperty("status").GetString();
        words.Text = sample.GetProperty("text").GetString();
        recognized.Visibility = copyWords.Visibility = ShowIf(!string.IsNullOrWhiteSpace(words.Text));
    }

    private static Grid AlertLine(FrameworkElement clock, FrameworkElement summary, FrameworkElement detail, Button? copy = null)
    {
        var fields = RustyUi.Cells((clock, .8), (summary, 1.25), (detail, 2.2));
        return Row(new Grid(), fields, copy is null ? new Grid { Width = 34 } : copy);
    }

    private void ShowAlerts(JsonElement alerts)
    {
        if (alerts.GetArrayLength() == 0) { ClearHistory(); return; }
        history.Children.Clear();
        history.Children.Add(Hint($"Newest first  ·  {alerts.GetArrayLength()} of 50 alerts held in memory. Right-click an alert to copy it."));
        var header = RustyUi.Inset(AlertLine(RustyUi.Cell("Time", true, true), Caption("Alert"), Caption("Reading")));
        header.Padding = new(8, 5, 8, 5);
        history.Children.Add(header);
        foreach (var alert in alerts.EnumerateArray())
        {
            var time = RustyUi.Cell(alert.GetProperty("clock").ToString(), true);
            var summary = Wrap(alert.GetProperty("summary").ToString());
            var detail = Wrap(alert.GetProperty("detail").ToString());
            var text = $"{time.Text}   ·   {summary.Text}\n{detail.Text}";
            var menu = CopyMenu("Copy alert", () => text);
            foreach (var field in new[] { time, summary, detail })
            {
                field.IsTextSelectionEnabled = true;
                field.VerticalAlignment = VerticalAlignment.Center;
                field.ContextFlyout = menu;
            }
            var copy = IconButton("\uE8C8", $"Copy alert at {time.Text}");
            copy.Click += async (_, _) => await GuardAsync(() => CopyAsync(text));
            var info = new StackPanel { Spacing = 4, Children = { detail }, VerticalAlignment = VerticalAlignment.Center };
            if (!alert.GetProperty("notified").GetBoolean())
                info.Children.Add(Hint("Windows could not show a notification. Check notification settings."));
            var row = AlertLine(time, summary, info, copy);
            row.Margin = new(8, 0, 8, 0);
            row.ContextFlyout = menu;
            history.Children.Add(row);
        }
        var first = alerts[0];
        latestAlert.Content = Row(new FontIcon { Glyph = "\uE7F4", FontSize = 16 },
            Wrap($"{first.GetProperty("summary")}  ·  {first.GetProperty("clock")}"), Caption("View alerts"));
        latestAlert.Visibility = Visibility.Visible;
        Notify(first.GetProperty("summary").GetString() ?? "New alert.");
    }

    partial void OnPreviewClosed()
    {
        polling.Stop();
        ClearPreview();
        history.Children.Clear();
    }
}
