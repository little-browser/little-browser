// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The load progress line (docs/ux.md §2): a thin line along the page's edge that grows as the
//! shown page loads and fades out once it has. Every platform draws it; the rules of what it
//! shows are here.

/// The line's height in pixels (desktop) or density-independent pixels (mobile).
pub const HEIGHT: i32 = 2;
/// How long the line takes to catch up with the page's progress, in milliseconds.
pub const GROW_MS: i64 = 200;
/// How long the line takes to fade out once the load is done, in milliseconds.
pub const FADE_MS: i64 = 250;

/// The shown page's load, as the engine reports it: whether it is loading a new document (not a
/// change within the page, such as a "#" link) and how far it has got, 0 to 1 (Chromium's
/// estimate starts at 0.1).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PageLoad {
    pub loading: bool,
    pub progress: f64,
}

/// What the line shows.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Line {
    pub visible: bool,
    /// How much of the page's width it fills, 0 to 1. It never shrinks during one load.
    pub fraction: f64,
    /// The load is done: the line is full and fades out (then [`faded_out`]).
    pub finishing: bool,
}

fn clamped(progress: f64) -> f64 {
    if progress.is_nan() {
        0.0
    } else {
        progress.clamp(0.0, 1.0)
    }
}

/// Another page is shown (a tab switch, a new window): the line shows its load as it is, with no
/// fade from the page shown before.
pub fn reset(load: PageLoad) -> Line {
    if load.loading {
        Line {
            visible: true,
            fraction: clamped(load.progress),
            finishing: false,
        }
    } else {
        Line::default()
    }
}

/// The shown page's load changed: a load that starts shows the line at its progress (also while
/// the last one fades); one going on only grows it; one that ends fills it and fades it out.
pub fn update(line: Line, load: PageLoad) -> Line {
    if load.loading {
        if !line.visible || line.finishing {
            // A new load: from its own progress, not from where the last one ended.
            return reset(load);
        }
        return Line {
            fraction: line.fraction.max(clamped(load.progress)),
            ..line
        };
    }
    if line.visible && !line.finishing {
        return Line {
            visible: true,
            fraction: 1.0,
            finishing: true,
        };
    }
    line
}

/// The fade is over: the line is gone, unless a new load started meanwhile.
pub fn faded_out(line: Line) -> Line {
    if line.finishing {
        Line::default()
    } else {
        line
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loading(progress: f64) -> PageLoad {
        PageLoad {
            loading: true,
            progress,
        }
    }

    const DONE: PageLoad = PageLoad {
        loading: false,
        progress: 1.0,
    };

    fn shown(fraction: f64) -> Line {
        Line {
            visible: true,
            fraction,
            finishing: false,
        }
    }

    #[test]
    fn nothing_shown_while_nothing_loads() {
        assert_eq!(update(Line::default(), DONE), Line::default());
    }

    #[test]
    fn grows_with_the_load() {
        let line = update(Line::default(), loading(0.1));
        assert_eq!(line, shown(0.1));
        assert_eq!(update(line, loading(0.6)).fraction, 0.6);
    }

    #[test]
    fn never_shrinks_during_a_load() {
        let line = update(Line::default(), loading(0.7));
        // A redirect makes Chromium's estimate start over.
        assert_eq!(update(line, loading(0.1)).fraction, 0.7);
    }

    #[test]
    fn fills_and_fades_when_the_load_ends() {
        let line = update(update(Line::default(), loading(0.4)), DONE);
        assert_eq!(
            line,
            Line {
                visible: true,
                fraction: 1.0,
                finishing: true
            }
        );
        // Another report of the ended load changes nothing.
        assert_eq!(update(line, DONE), line);
        assert_eq!(faded_out(line), Line::default());
    }

    #[test]
    fn a_load_that_starts_while_the_last_fades_starts_over() {
        let fading = update(update(Line::default(), loading(0.5)), DONE);
        let line = update(fading, loading(0.1));
        assert_eq!(line, shown(0.1));
        // The old fade ending doesn't hide the new load.
        assert_eq!(faded_out(line), line);
    }

    #[test]
    fn another_page_shown_takes_its_load_as_it_is() {
        // A tab still loading, behind: its own progress, even if lower than the last page's.
        assert_eq!(reset(loading(0.3)), shown(0.3));
        // A loaded tab: nothing, and no fade from the one before.
        assert_eq!(reset(DONE), Line::default());
    }

    #[test]
    fn progress_out_of_range_is_clamped() {
        assert_eq!(update(Line::default(), loading(-1.0)).fraction, 0.0);
        assert_eq!(update(shown(0.2), loading(3.0)).fraction, 1.0);
        assert_eq!(reset(loading(2.0)).fraction, 1.0);
        assert_eq!(reset(loading(f64::NAN)).fraction, 0.0);
    }
}
