# vimreader

A feed reader for the terminal with Vim's keys, after the outline in Dynomight's
[Why people don't use RSS readers](https://dynomight.net/feed-readers/). It runs in kitty and
Ghostty.

> **Note:** vimreader is written extensively with AI assistance (Claude Code). Anyone not
> comfortable with AI-generated code should take that into account before using it. Commits,
> issues and pull requests carry no per-item AI byline; this note stands for all of them.

Home is an outline: every subscription, the one that published last on top, with its latest posts
folded under it. There are no unread counts and no flat list of everything. A post that has been
read dims and stays where it is.

```sh
just run add dynomight.net        # a site or its feed; the feed is found from the page
just run import subscriptions.opml
just run                          # the reader; ? lists the keys
```

The subscriptions are also a file to edit, `~/.config/vimreader/feeds.toml` (or `$VIMREADER_FEEDS`,
or `--feeds`):

```toml
[[feed]]
url = "dynomight.net"        # a site, or its feed's own address

[[feed]]
url = "https://simonwillison.net/atom/everything/"
title = "Simon Willison"     # shown in place of the feed's own title
```

Whatever it lists that isn't subscribed to yet is subscribed to at start, on `:sync`, and by
`vimreader refresh`, so a deleted database fills itself again. `:add`, `:import` and `:unsubscribe`
edit the file, keeping its comments. Taking a line out of the file by hand doesn't unsubscribe.

The database is `vimreader.db` in `$VIMREADER_DATA`, or `~/.local/share/vimreader`.

## Layout

- `crates/vr-core`: the store (SQLite), fetching and finding feeds, `feeds.toml`, OPML, and a post's
  HTML as blocks.
- `crates/vr-tui`: the outline, the reader, and the `vimreader` binary.

## Working on it

```sh
just ci                   # formatting, clippy with warnings as errors, every test
just live start           # the release build in a kitty window of its own, to drive and read back
just changelog-preview    # what the next release would add
just bump && just release # version, CHANGELOG.md, tag, GitHub release
```

Commits are [Conventional Commits](https://www.conventionalcommits.org): `feat(reader): …`,
`fix(fetch): …`, with `docs`, `refactor`, `perf`, `test`, `ci`, `build` and `chore` for the rest.
[git-cliff](https://git-cliff.org) writes `CHANGELOG.md` from them, so a subject line says what
changed for someone using the program.

## Where it is

A working spike, on the way to a daily driver: subscribe, fetch, the outline, a reader that
remembers its place and shows a post's pictures, `feeds.toml`, and the full text for feeds that
only carry summaries. What's
next is in the [issues](https://github.com/gabrielgellner/vimreader/issues).

## Licence

GPL-3.0-or-later. See [LICENSE](LICENSE).
