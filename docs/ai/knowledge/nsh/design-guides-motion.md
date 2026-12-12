# NSH 0.8.0 motion system: native UI-thread animation, tool taxonomy, and the required motion inventory

**Learned:** 2026-12-12 · **Updated:** —
**Applies to:** NSH docs 0.8.0 (design guides § Motion; animation docs `docs/animation`)
**Confidence:** verified
**Sources:** NSH docs tool, topics `docs/design-guides` § Motion and `docs/animation` (page intro). Gallery confirmation: [`gallery-rs-motion.md`](gallery-rs-motion.md).

## Core principle

Motion **explains change** (where something came from/went, what the press
did, what is live) and *nothing else*: never ambient decoration, never a
default added to every component. Everything runs **on the UI thread** —
transitions, motions, springs, layout animations and shaders play at frame
rate with zero app-code work per frame (Core Animation/display link on
iOS; UI-thread animator on Android). This is the engine behind the
`bind_*` candy in the gallery note.

## Choose the lightest tool by what changes

| Change | Tool |
|---|---|
| A state style (hover/press/selected/open/disabled/color) | Transition (`transition` + `duration-*` + `ease-*`) |
| A view enters/leaves | A motion / popup `*StartingStyle`–`*EndingStyle` |
| Items arrive together | Motion with capped index delay (`Animated.stagger`) |
| An element moves between places | Animated value with `timing` |
| A throw/drag/release | `spring`/`decay` **with the gesture's velocity** |
| Playful acknowledgement | Low-damping spring or overshooting keyframes |
| Layout changed by the user's action | `LayoutAnimation` before that one update |
| Something live/continuous | `Shader` with animated-value uniforms |
| Follows scroll/pointer | Animated values bound/interpolated to it |

Order of lightness: transition → motion → animated value → shader.

## The motion inventory is *required*

Every screen gets a written inventory (in `DESIGN.md` or the PR) **before
the code**, enumerating: press/hover per control; glyph/label swaps;
selection moves; content arrive/leave; surfaces open/close; layout changes
the user caused; released drags; loading/progress/streaming; live things —
each with its tool + tokens + what reduced motion does, verified in the
running app before "done". An inventory that is all "fade in"/"hover
color" is not done. Directly applicable to Galvanized's fleet-verification
protocol (screenshots per landing pair well with this).

## Motion tokens

| Token | Value | For |
|---|---|---|
| `instant` | 120 ms | hover wash, color change |
| `fast` | 180 ms | press, control state |
| `base` | 240 ms | moving into place (selection slide, glyph swap, menu leaving) |
| `slow` | 360 ms | reveals: menu/dialog opening, a pop |
| `slower` | 500 ms | unhurried entrances (list wave) |

Easings: ease-out entering, ease-in-out between places, ease-in leaving,
press soft-settle `cubic-bezier(0.22, 1, 0.36, 1)`. Distances 4/8/16pt.
Scales: press 0.95–0.97, enter 0.9–0.97. Most under 300 ms; desktop pointer
feedback under 200 ms; **leaving is faster than entering**. Springs only
for throws/physical feel; critically damped for structural motion,
overshoot (stiffness ≈ 180, damping < 12) reserved for joyful
acknowledgements.

## Named recipes (the candy layer, normative)

- **Layered control feedback**: hover = translucent wash (120 ms, never
  grows the control or moves neighbors); press = whole-control scale to
  ~0.97 (icon buttons 0.95) with deepening wash; **glyph swap = old
  shrinks+fades while new grows** (240 ms), not a jump; changed labels fade
  in rising a few points; cards never lift or resize on hover.
- **Popups grow from their trigger**: from ~0.97 scale + transparent,
  growing out of the nearest corner (`transformOrigin`), slid a few points
  toward it; leave the same way, faster, no overshoot. Dialogs rise ~10 pt
  from 0.97 while the scrim fades; toasts slide from their edge.
- **One sliding selection**: tabs/segmented/sidebar draw ONE selection
  background that slides (animated value, ease-in-out), never per-item
  backgrounds switching — exactly the gallery's `Segmented` indicator
  pattern; bind to scroll offset to follow lists natively.
- **Lists enter as a wave, once per page entry**: rows fade from a few
  points, ~50 ms apart, delay capped at the first 10–12 rows; recycled
  cells and data ticks play nothing.
- **Loading gives way, doesn't pop**: skeleton pulses, then fades out as
  content fades in over it.
- **Navigation follows history** (back animates back); sibling switches
  cross-fade. Layout glides only when the user's action caused it.
- Hand the released gesture's velocity to the spring; interruption resumes
  from current value, never restarts; continuous previews stay put instead
  of dismissing/re-entering.

## Performance + reduced motion

Create a motion once in a component body (one in a re-running binding
replays); animate **opacity and transform**, not width/height/position;
make only what moves; feed shaders via animated-value uniforms and `paused`
when idle offscreen. Honor `motion-reduce:` / `reduceMotion()` everywhere —
every state stays understandable with all motion off.

Animation doc confirmation: six tools (Motion presets/custom keyframes,
Transitions, Keyframe animations, Keyframes, Animated values,
LayoutAnimation); transitions can run on spring physics
(`transitionTimingFunction: "spring(620,36)"` → class
`ease-spring-[620,36]`, duration ignored, settles ~380 ms with ~4%
overshoot); built-in `spin`/`ping`/`pulse`/`bounce` keyframes run natively.
