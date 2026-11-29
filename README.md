# days-of-our-lives


A simple, plugin based desktop bar for [Hyprland](https://hypr.land), written in Rust
with GTK4 and gtk4-layer-shell. 
This is a vibe-coded hyperland bar with some plugin functionality that I want. It may not be of any use to you.

- **Plugins are programs.** Anything named `dool-plugin-<name>` on your `$PATH` is a
  plugin. It draws an SVG picture and gets mouse events as JSON over stdin/stdout —
  write one in any language.
- **Bars anywhere.** Any number of bars, on any display and any screen edge (left and
  right bars are vertical), with margins and reserved space.
- **TOML for structure, CSS for looks.** Global settings in `/etc/days-of-our-lives/`,
  overridden by `~/.config/days-of-our-lives/`. Styling is real GTK CSS and reloads live.

Included plugins:

| Plugin | What it shows |
|--------|---------------|
| `clock` (Python) | an analogue clock, rendered by [py-analogue-clock](https://github.com/miekmesserschmidt/py-analogue-clock); your own SVG faces work |
| `calendar` | today's events from ICS feeds (one colour per feed) on a 24 h timeline, with a progress shade and a "now" line; hover an event for its name; optionally several days (rows on a horizontal bar, columns on a vertical one); scroll for the next / previous day; a date header with a calendar icon; horizontal or vertical |
| `workspaces` | a grid of Hyprland workspaces with their windows as tiny rectangles; click to switch |
| `windows` | an icon per window on the active workspace; click to focus |
| `day-display` | the current date (and time) from an SVG template with `{tags}` like `{daynum}`, `{month}`, `{hour}`; by default a one-day calendar page; point `template` at your own SVG |

The full design is in [design/plan.md](design/plan.md).

## Install (Nix)

```bash
nix run github:miekmesserschmidt/days-of-our-lives          # try it
nix profile install github:miekmesserschmidt/days-of-our-lives
```

On NixOS, use the module (it writes the global config to `/etc` and starts the bar as a
systemd user service):

```nix
{
  inputs.days-of-our-lives.url = "github:miekmesserschmidt/days-of-our-lives";
  # in your configuration:
  imports = [ inputs.days-of-our-lives.nixosModules.default ];
  programs.days-of-our-lives = {
    enable = true;
    settings.bars.main = { output = "*"; edge = "top"; };
    plugins = {
      clock = { plugin = "clock"; position = { section = "start"; }; };
      workspaces = { plugin = "workspaces"; position = { section = "end"; }; };
    };
    style = ''
      .bar { background-color: rgba(30, 30, 46, 0.8); }
    '';
  };
}
```

## Start

- systemd (restarts on crash): `systemctl --user enable --now days-of-our-lives`
  (the unit is in `share/systemd/user/`). Without UWSM, import Hyprland's environment
  first: `exec-once = dbus-update-activation-environment --systemd --all`.
- or in your Hyprland config: `exec-once = days-of-our-lives`

Only one bar process runs per Wayland display, so doing both is harmless
(`--no-lock` lifts this, for development).

## Configure

```text
/etc/days-of-our-lives/config.toml        ~/.config/days-of-our-lives/config.toml
/etc/days-of-our-lives/style.css          ~/.config/days-of-our-lives/style.css
/etc/days-of-our-lives/plugins.d/*.toml   ~/.config/days-of-our-lives/plugins.d/*.toml
```

User files are deep-merged over the global ones (tables key by key; other values are
replaced). A user `plugins.d/clock.toml` overrides the global `clock.toml`;
`enabled = false` switches a global bar or plugin instance off. `--config-dir <dir>`
uses another user dir; `$DOOL_ETC_DIR` replaces `/etc/days-of-our-lives`. TOML is read
at start (restart the bar after changes); CSS reloads live.

### Bars — `config.toml`

```toml
plugin_path = []          # extra dirs searched for dool-plugin-* before $PATH
log_level = "info"        # error | warn | info | debug

[bar_defaults]            # shared by all bars; any bar key can go here
margin = 0                # 6 | [vertical, horizontal] | [top, right, bottom, left]
gap = 0                   # extra space kept free between bar and windows

[bars.main]
output = "*"              # connector name (hyprctl monitors), "*" = every display
edge = "top"              # top | bottom | left | right

[bars.side]
output = "DP-1"
edge = "left"
margin = [8, 0, 8, 8]
```

| Key | Default | Meaning |
|-----|---------|---------|
| `output` | `""` | connector name (`hyprctl monitors`); `"*"` = a copy on every display; `""` = the compositor's choice |
| `edge` | `"top"` | `top` \| `bottom` \| `left` \| `right`; left and right bars are vertical |
| `layer` | `"top"` | `background` \| `bottom` \| `top` \| `overlay` |
| `exclusive` | `true` | reserve screen space so windows don't overlap the bar |
| `margin` | `0` | px from the screen edges |
| `gap` | `0` | extra px kept free between the bar and windows |
| `enabled` | `true` | `false` switches the bar off (e.g. a global one) |

Without any `[bars.*]`, there is one bar called `main` built from `[bar_defaults]`.
The bar's thickness is set in CSS (see [Styling](#styling)).

### Plugin instances — `plugins.d/*.toml`

Each file is one plugin instance, named after the file (`clock.toml` → instance
`clock`, CSS `#clock`). The same plugin can run several times under different names.
Besides the plugin's own keys, every file has:

```toml
plugin = "calendar"       # required: runs dool-plugin-calendar
enabled = true            # false switches the instance off

[position]
bar = ["main", "side"]    # one bar or several (default "main")
section = "center"        # start | center | end (default start)
order = 0                 # sort key within the section (lower first)
expand = false            # true: take the remaining space along the bar
```

Relative paths in a plugin's config are relative to its TOML file; `~/` is `$HOME`.

### Commands

```bash
days-of-our-lives                        # run the bar (same as `run`)
days-of-our-lives check-config           # validate everything, show missing plugins
days-of-our-lives plugins list           # installed plugins and which instances use them
days-of-our-lives plugins init calendar [instance]   # write a plugin's documented
                                                     # default config to plugins.d/
days-of-our-lives --config-dir DIR --log-level debug
days-of-our-lives --no-lock              # run even if a bar is already running
dool-plugin-<name> --default-config      # a plugin's documented default config
```

### Examples

- [examples/etc/days-of-our-lives](examples/etc/days-of-our-lives) — a global config
  with a top bar.
- [examples/left-clock](examples/left-clock) — a 48 px wide bar on the left: clock
  (custom face `plugins.d/clock.svg`), vertical calendar, 4×4 workspace grid and window
  icons. Try it with `days-of-our-lives --config-dir examples/left-clock`.
- [examples/multi-day](examples/multi-day) — the calendar showing yesterday, today
  and tomorrow on a top bar (as rows) and a right bar (as columns); scroll through the
  days, it returns to today after 5 s. Also `day-display` twice: the built-in calendar
  page and a custom template with the date and a ticking time.

## Plugins

Every option below is optional except where noted; the values shown are the defaults.
Colours are `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa` or CSS names; `""` usually means
"the slot's CSS text colour".

### clock

An analogue clock, rendered by
[py-analogue-clock](https://github.com/miekmesserschmidt/py-analogue-clock). Hover for
the date.

```toml
plugin = "clock"
face = ""                          # "" = the bundled face, or the path of your own SVG
update_interval_seconds = "auto"   # "auto" = 1 with a second hand, else 60; or seconds
timezone = ""                      # IANA zone, e.g. "Africa/Johannesburg"; "" = local
tooltip_format = "%A, %d %B %Y"    # strftime; "" = no tooltip
```

A custom face is any SVG with elements `id="hour-hand"`, `id="minute-hand"` and
optionally `id="second-hand"`, drawn pointing at 12. They turn around the centre of the
SVG, or around an element `id="transform-center"` (per hand:
`transform-center-hour`, `-minute`, `-second`). See
[examples/left-clock/plugins.d/clock.svg](examples/left-clock/plugins.d/clock.svg).

### calendar

Events from ICS feeds on a 24 h timeline, one colour per feed, with the elapsed part of
the day shaded and a "now" line. Overlapping events share the width in lanes; all-day
events are a thin strip.

- **Hover** an event for its name, time, calendar and location; hover a date header for
  the full date.
- **Scroll** down / up for the next / previous day (`reverse_scroll` swaps this, e.g.
  for touchpads with natural scrolling). Past days are fully shaded, future days not at
  all; the now line is only on today.
- After the pointer leaves, it **returns to today** (`return_to_current_day`).
- **Several days:** `display_days_backward` / `display_days_forward` add days before /
  after the current one — rows on a horizontal bar, columns on a vertical one, with
  aligned timelines.

```toml
plugin = "calendar"
orientation = "auto"               # horizontal | vertical | auto (= follow the bar)
refresh_seconds = 120              # reload every feed this often (minimum 10)
show_all_day = true                # thin strip for all-day events
hour_labels = true                 # hour ticks with labels (if there is room)
now_line_color = "#ff5555"
now_line_width = 2
past_shade = "#00000066"           # overlay on the elapsed part of the day
text_color = ""                    # labels; "" = CSS text colour
event_text_color = "#11111b"       # titles on the events
tooltip = true                     # hover tooltips
tooltip_details = true             # add time, calendar name and location
hover_outline = ""                 # outline of the hovered event; "" = text colour
show_date = true                   # header per day: calendar icon + "Sun 29"
today_highlight = ""               # header background on today; "" = light text colour
return_to_current_day = true       # back to today after the pointer leaves …
return_to_current_day_timeout_s = 10   # … this many seconds later (0 = at once)
reverse_scroll = false             # true: scroll up = next day
display_days_backward = 0          # extra days before the current one
display_days_forward = 0           # extra days after it (at most 31 days in all)

[[calendars]]                      # one table per feed (any number)
name = "work"                      # shown in tooltips
color = "#89b4fa"                  # required
show_text = true                   # false: blocks only (hover still shows the name)
# exactly one of:
url = "https://example.com/work.ics"           # https://, webcal:// or file://
# url_file = "~/.config/days-of-our-lives/secrets/work-ics-url"   # a file holding a secret URL
# path = "work.ics"                            # a local file
```

Feeds handle recurring events (`RRULE`, `RDATE`, `EXDATE`, moved or cancelled
instances), time zones and all-day events. Downloads are cached in
`~/.cache/days-of-our-lives/calendar/`, so events show at once and offline. Secret URLs
are never logged.

### workspaces

A `columns × rows` grid of Hyprland workspaces, each with its windows as small
rectangles at their real positions. **Click** a cell to switch to it, **scroll** to step
to the next / previous workspace, **hover** for its windows.

```toml
plugin = "workspaces"
columns = 3
rows = 2
this_output_only = true            # true: this display's workspaces (in id order);
                                   # false: workspaces first .. first+columns*rows-1
first = 1
show_windows = true
show_numbers = false
active_color = "#cba6f7"
workspace_color = "#313244"
window_color = ""                  # "" = CSS text colour
focused_window_color = "#f5c2e7"
hover_color = "#45475a"
tooltip = true
poll_seconds = 2                   # safety-net refresh; 0 = off
```

### windows

An icon per window on this display's active workspace. **Click** to focus it,
**middle-click** to close it (if enabled), **hover** for its title.

```toml
plugin = "windows"
columns = 4                        # at most columns*rows icons; then the last is "+N"
rows = 1
order = "position"                 # position (on screen) | focus (most recent first) | class
icon_theme = ""                    # "" = the default GTK icon theme
highlight_focused = true
highlight_color = ""               # "" = CSS text colour
hover_color = "#45475a"
tooltip = true
middle_click_closes = false
```

### day-display

The current date — and the time, if you like — drawn from an SVG template. Tags in
braces such as `{daynum}` or `{month}` are replaced by the current values. The built-in
template is a one-day calendar page (red header, binder rings, short month, day of
the month); point `template` at your own SVG for any other look.

```toml
plugin = "day-display"
template = ""                      # "" = the built-in page, or the path of your SVG
tooltip = "{day} {daynum} {month} {year}"   # same tags; "" = no tooltip
timezone = ""                      # IANA zone, e.g. "Africa/Johannesburg"; "" = local
interval_ms = 0                    # redraw interval; 0 = as often as the template needs

[position]
bar = "main"
section = "start"
```

**Tags** (example values for Sunday 29 November 2026, 14:05:09.042, UTC+2):

| Tag | Value | Example |
|-----|-------|---------|
| `{year}` | year | `2026` |
| `{shortyear}` | year, 2 digits | `26` |
| `{month}` | month name | `November` |
| `{shortmonth}` | short month name | `Nov` |
| `{monthnum}` | month number (1–12) | `11` |
| `{daynum}` | day of the month (1–31) | `29` |
| `{ordinal}` | English ordinal suffix of the day | `th` (`{daynum}{ordinal}` → `29th`) |
| `{day}` | weekday name | `Sunday` |
| `{shortday}` | short weekday name | `Sun` |
| `{weekday}` | weekday number, ISO (Monday = 1 … Sunday = 7) | `7` |
| `{yearday}` | day of the year (1–366) | `333` |
| `{week}` | ISO week number (1–53) | `48` |
| `{date}` | ISO date | `2026-11-29` |
| `{time}` | 24 h time | `14:05` |
| `{hour}` | hour, 24 h, 2 digits | `14` |
| `{hour12}` | hour, 12 h (1–12) | `2` |
| `{ampm}` | `AM` / `PM` | `PM` |
| `{minute}` | minute, 2 digits | `05` |
| `{second}` | second, 2 digits | `09` |
| `{millisecond}` | millisecond, 3 digits | `042` |
| `{utcoffset}` | offset from UTC | `+02:00` |
| `{color}` | the slot's CSS text colour | `#cdd6f4` |
| `{font}` | the slot's CSS font family | `sans-serif` |

**Formats** go after a colon:

| Format | For | Example | Result |
|--------|-----|---------|--------|
| `upper` | words | `{month:upper}` | `NOVEMBER` |
| `lower` | words | `{shortday:lower}` | `sun` |
| `0N` | numbers: zero-pad to N digits | `{daynum:02}/{monthnum:02}` | `06/03` on 6 March |
| `N` | numbers: pad with spaces to N | `{daynum:2}` | `␣6` on the 6th |

`{hour}`, `{minute}` and `{second}` are zero-padded to 2 and `{millisecond}` to 3 by
default; `{hour:1}` drops the padding (`9` instead of `09`). Names are English.

**Writing a template.** Start from the built-in one:

```bash
dool-plugin-day-display --default-template > ~/.config/days-of-our-lives/plugins.d/day.svg
```

then set `template = "day.svg"`. A template is any SVG; tags work in text and in
attributes, and their values are XML-escaped. For example:

```svg
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 120 40" width="120" height="40">
  <g font-family="{font}" fill="{color}" text-anchor="middle">
    <text x="60" y="15" font-size="13">{shortday} {daynum}{ordinal} {shortmonth:upper}</text>
    <text x="60" y="35" font-size="18" font-weight="600">{hour}:{minute}:{second}</text>
  </g>
</svg>
```

- Only known tags with a valid format are replaced; anything else in braces — CSS in a
  `<style>` element, `{month:02}` — stays as it is. Unknown `{words}` are logged as a
  warning (check the bar log for typos).
- The bar scales the template into the slot keeping its aspect ratio (from `viewBox`
  or `width`/`height`). Give the slot a matching size in CSS, e.g.
  `#day-display { min-width: 32px; }` on a horizontal bar or `min-height` on a vertical one.
- `{color}` and `{font}` make a template follow your theme; fixed colours work too.
- It redraws every minute, every second if the template uses `{second}`, and every
  100 ms with `{millisecond}` (or every `interval_ms`). Only changed pictures are sent
  to the bar, so a date-only template costs one redraw a day.
- Use several instances (e.g. `plugins.d/day-display.toml` and `plugins.d/day-text.toml`,
  both `plugin = "day-display"`) for several looks; see
  [examples/multi-day](examples/multi-day).

## Styling

GTK4 CSS ([reference](https://docs.gtk.org/gtk4/css-properties.html)), from the global
and then the user `style.css`; edits apply live. Selectors:

```text
.bar#<bar>  .top .bottom .left .right  .horizontal .vertical  .output-<connector>
.section.start  .section.center  .section.end
.slot#<instance>  .plugin-<plugin>  .crashed  .missing  :hover
tooltip
```

```css
.bar { background-color: rgba(30, 30, 46, 0.6); border-radius: 10px; }
.bar.horizontal { min-height: 36px; }       /* thickness */
.bar.vertical   { min-width: 56px; }
#clock { min-width: 36px; }                 /* slot size along the bar */
.bar#side #calendar { min-height: 400px; }  /* per bar */
.slot:hover { background-color: rgba(255, 255, 255, 0.1); }
```

The bar's text colour and font are passed to plugins, so they follow your theme.
Plugins draw at the slot's size: set `min-width` (horizontal bars) or `min-height`
(vertical bars) per instance, or `expand = true` in `[position]` to fill the remaining
space.

## Writing a plugin

A plugin is an executable `dool-plugin-<name>` that:

1. answers `--describe` with one JSON line, e.g.
   `{"name":"hello","description":"says hi","protocol":1,"version":"0.1.0"}`, and
   `--default-config` with an example TOML;
2. reads one JSON message per line from stdin: first `init` (size, scale, orientation,
   computed style, its config), then `resize`, `style` and mouse events
   (`mouseenter`, `mousemove`, `mousedown`, `mouseup`, `click`, `mouseleave`, `wheel`);
3. writes JSON lines to stdout: `{"type":"svg","svg":"<svg …>"}` whenever its picture
   changes, `{"type":"tooltip","text":"…"}` (or `null`), and `{"type":"log",…}`;
4. exits when stdin is closed.

Mouse positions are in your own SVG coordinates, and `targets` lists the `id`s of the
SVG elements under the pointer — give clickable things an id and you need no hit
testing code. See [plugins/examples/hello.sh](plugins/examples/hello.sh) (shell, 10
lines), [plugins/examples/mouse-echo](plugins/examples/mouse-echo) (Python, using
[plugin-sdk-python/dool_plugin.py](plugin-sdk-python/dool_plugin.py)) and the Rust SDK
in [crates/plugin-sdk](crates/plugin-sdk). The full protocol is in section 4 of the plan.

## Develop

```bash
nix develop
cargo build --workspace && cargo test --workspace && cargo clippy --workspace --all-targets
python3 -m pytest plugins/clock/tests
# try it with a throw-away config dir:
cargo run -p days-of-our-lives -- --config-dir /tmp/dool-test --log-level debug
```

`./run.sh [--release] [CONFIG_DIR] [BAR COMMAND / OPTIONS…]` does it all in one go: it
builds everything (entering `nix develop` if there is no working `cargo`), puts the
freshly built plugins first on `$PATH` and runs the bar with `--config-dir CONFIG_DIR`
(default `examples/left-clock`), ignoring `/etc/days-of-our-lives`. It passes
`--no-lock`, so it runs next to a bar that is already running:

```bash
./run.sh examples/multi-day --log-level debug
./run.sh examples/multi-day check-config
```

Targets Hyprland 0.55 (Lua dispatcher syntax), GTK ≥ 4.12, gtk4-layer-shell ≥ 1.0.
Logs: stderr and `~/.local/state/days-of-our-lives/bar.log`.

## License

MIT
