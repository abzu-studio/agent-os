# Accessibility

The `a11y` module makes Agent OS easier to see, read and use without a mouse.
Turn it on in Settings (**Super+I**, Modules) or in your host file:

```sh
MODULES=(a11y)
```

Then open **Settings > Accessibility**, or the companion app's Settings tab.
Every setting lands at once and stays across logins.

## What it changes

| Setting | What you get |
|---|---|
| Text size (100 to 200%) | Every Agent OS tool draws its text and controls larger: the bar, the cards, the palette, Settings, the mixer, Bluetooth, the task manager, voice. Panels grow as far as their window allows. GTK 4 apps follow (`text-scaling-factor`), and so does the companion app. **Super+=** and **Super+-** step it. |
| High contrast | Black (or, in a light theme, white) surfaces, text at full strength, and every accent and status colour moved until it reads at 7:1 or more (WCAG AAA). The focused window gets a 2 px accent frame. GTK 4 apps switch to their high-contrast style. |
| Reduce motion | No springs, slides or glides in the tools, the agents' scope traces stand still, Hyprland's window and workspace animations are off, GTK apps drop theirs (`enable-animations`), and the companion app stops its transitions. |
| Colour-blind safe colours | Good and bad states use Okabe and Ito's blue-green and vermillion, which every kind of colour vision tells apart. States never rely on colour alone: toggles say ON and OFF, and an agent's trace has a different shape for working, waiting and failed. |
| Screen reader | [Orca](https://orca.gnome.org) reads aloud what apps publish over AT-SPI: GTK and Qt apps, Brave, and Agent OS's own panels (Settings, the command palette, the mixer, Bluetooth, voice, the task manager), which follow the keyboard focus. **Super+Alt+S** turns it on or off from anywhere. |

## The keyboard

Every Agent OS panel can be used without a mouse:

- **Tab** and **Shift+Tab** (or the arrow keys) move between controls; the
  control with focus wears the accent corner ticks, like the one under the pointer.
- **Enter** or **Space** presses it.
- **Left** and **Right** move a slider, fader or knob by a twentieth.
- **Esc** closes the panel (or an open list first).

The command palette (**Super+K**) and the task manager were keyboard-first
already. **Super+H** lists every keybind.

## Cost

Nothing runs for the module. The tools read one small file,
`~/.config/agent-os/a11y`, when they load the theme, and pick up a change through
the theme watch they already have. Without the module, the accessibility bus
(`at-spi-dbus-bus.service`) stays masked, so no app starts it; with the module,
it starts when the first app asks, which lets Orca read apps that opened before it.
Orca and its voice (espeak-ng) run only while the screen reader is on.

Agent OS's panels draw their own pixels, so they describe themselves to Orca:
each clickable area becomes a button named by the text inside it, the rest of
the text becomes labels, and the control the keyboard is on has the focus (in the
command palette, the selected result, so Orca reads each result as you move).
Orca can also move the focus or press a button. This part (AccessKit and its
D-Bus connection, about 2.3 MB per panel) is built into the panels only while
the module is on, and runs only while the screen reader is on.

From a terminal:

```sh
scripts/a11y                    # the settings
scripts/a11y set text 1.5       # 1, 1.25, 1.5, 1.75 or 2
scripts/a11y set contrast 1     # contrast, still, safe, reader: 0 or 1
scripts/a11y reader toggle
```

Switching the module off puts everything back: the file goes, the GTK settings
return to their defaults and Orca stops.

## Limits

- The bar, the palette and the notification cards are not read yet; the
  terminal (kitty) has no AT-SPI support.
- Turning the module on or off rebuilds the panels (`install.sh tools`).
- Text size on a narrow window: a panel that already fills its tile can only
  grow with the tile. Display > Scale enlarges everything on a monitor.
