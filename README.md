# vimreader

A feed reader for the terminal with Vim's keys, after the outline in Dynomight's
[Why people don't use RSS readers](https://dynomight.net/feed-readers/). It runs in kitty and
Ghostty.

> **Note:** vimreader is written extensively with AI assistance (Claude Code). Anyone not
> comfortable with AI-generated code should take that into account before using it. Commits,
> issues and pull requests carry no per-item AI byline; this note stands for all of them.

Home is an outline: every subscription, the one that published last on top, with its latest posts
folded under it. There are no unread counts and no flat list of everything, and a post that has
been read looks the same as one that hasn't: nothing in the outline is left over to be dealt with.

`S` on a post puts it on the *Shelf*, a line at the top of the outline that folds like a blog, to
read later. A post left part-way down is there without being asked, and a post read to its end
leaves it. Nothing counts what's on it.

Each blog has a level, moved with `<` and `>` on it: *pinned* blogs are above the rest in a fixed
order, with every post shown until it's read; *quiet* ones are under the rest, on one line each
until opened.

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

[[feed]]
url = "theangrygm.com"
full_text = true             # read its posts from their own pages; false for never
level = "pinned"             # or "quiet"; < and > in the outline write this
```

Whatever it lists that isn't subscribed to yet is subscribed to at start, on `:sync`, and by
`vimreader refresh`, so a deleted database fills itself again. `:add`, `:import` and `:unsubscribe`
edit the file, keeping its comments, and so do `vimreader add` and `vimreader remove` (which takes
an address or part of a title). Taking a line out of the file by hand doesn't unsubscribe.

A WordPress site that keeps its feed from the reader may still hand out its posts whole, at
`/wp-json/wp/v2/posts`; `add` falls back to that, and the address can be given outright. Videos and
recordings are left out of every subscription: a post that is a player with under 200 words beside
it, and on WordPress whatever the site files as video or podcast, or a stub of under 40 words.

## Reading

`q` comes back from a post or a list. In the outline it does nothing: `:q` quits, and `C-c`.

`r` in the outline fetches every subscription, and so does the reader by itself, half an hour after
the last time, so one left running in a tab of its own, a key away, has the day's posts.

A post has a cursor, moved as in Vim: `h j k l`, `w b e`, `0 ^ $`, `{ }`, `gg G`, `C-d C-u`, and
`H M L` for the top, middle and bottom of the window, here and in the outline and every list.

- A count before a key does it that many times: `3j`, `2w`. `5G` goes to the fifth line.
- `s` jumps to text in sight, as flash.nvim does: type what's there, then the letter that appears
  beside the match. `Enter` takes the nearest.
- `/` searches the post as you type, with a letter beside each match in sight to jump by. `n` and
  `N` go to the next and the previous, and `Esc` puts the search away.
- `]]` and `[[` go to the next and the previous heading, and `]b` and `[b` to the next and the
  previous post from the same blog.
- `Space` is the leader key. `Space Space` goes a page down, as `C-f` does.
- `zt`, `zz` and `zb` put the cursor's line at the window's top, middle and bottom.
- `:set nu rnu` numbers the lines down the left, counted from the cursor as in Vim, in a post and
  in the outline. `:set nonu nornu` takes them away. What's set is kept. Until `rnu` is set one way
  or the other, the outline is numbered from the cursor and a post isn't.
- In the outline `l` shows more of the blog the cursor is in, on its name or on any of its posts:
  from its name alone to its latest posts to all of them. `h` shows less, the same way. Only
  `Enter` reads a post.
- `Tab` and `S-Tab` go to the next and the previous link, and the bottom line shows where it goes.
- `Enter` reads the link here, with the article taken out of its page. `C-o` comes back and `C-i`
  goes forward again.
- `gx` opens the link or picture under the cursor in the browser, and `o` the post itself.
- A footnote's mark is in colour, and `Enter` on its line opens the note in a window by it. `Enter`
  again is the line's next note, and a digit follows that link of the note's. Notes that are
  cited are taken out of the post's end.
- Code is coloured where the page's own highlighter has marked its keywords, strings and
  comments, as Pygments, Chroma, Rouge, highlight.js and Prism do when they run on the server.
- A table's cells wrap to their columns and keep their links and emphasis. One too wide for the
  text's column takes the window to its right edge. One too wide even for that, whose columns
  would be narrower than their words, is set as a list: each row as its cells one under another,
  each after its column's heading.
- Equations are set in Unicode. In a line of text one is a line: `x_{n+1}` is `xₙ₊₁` and
  `\frac{a}{b}` is `a/b`. Set apart it has room: a fraction is stacked, a sum has its limits over
  and under it, a matrix is rows and columns between tall brackets. They're read from TeX left in
  the text for MathJax (`\(…\)`, `\[…\]`, `$…$`), from KaTeX and MathML, and from pictures of
  equations that carry what they were written as.
- A box that opens (`<details>`) is shut, with `▸` before its summary. `za` or `Enter` on its line
  opens it.
- `gl` lists the page's links: `Enter` reads one here, `o` opens it in the browser, `y` copies its
  address and `a` subscribes to its site. `gy` in the text copies the address of the link under
  the cursor, or the page's own.
- `K` shows what the word under the cursor means: from the dictionaries macOS has, and from
  Wiktionary when they don't have it or it isn't macOS.
- `f` switches between the feed's text and the full text from the post's page. A feed that only
  carries summaries is noticed, and the articles of its newest posts are fetched with the feed,
  as are posts that break off at "Read more". `full_text` in `feeds.toml` overrides the guess.
  A page that has its article in several blocks, with advertisements between, is put together.
  `:refetch` reads a post's page again, and on a subscription forgets what was taken from every
  post's page, so each is read afresh: the newest now and the rest when opened.
- Beside a post's age in the outline is how long it takes to read, at 230 words a minute. A post
  that's cut off in the feed and on its own page, because the rest is for those who pay or the
  page gave no article, says `cut off` there instead.

`Space b` opens a list of what there is to look through, narrowed by typing as a fuzzy picker
is: `Enter` takes the line the cursor is on, `C-n` and `C-p` or the arrows move, and `Esc` leaves.
In a page a link led to, that page's blog is the first line. An address typed there is looked
through too.

`Space f` (or `:blogs`) finds a blog by typing, in a list of some twelve hundred personal blogs
that have done well on Hacker News: `Enter` lists the blog's posts to look through, and `:add`
there subscribes. The list is fetched once and kept for a month.

The sources there unasked are Hacker News (`hn`) and its best of late (`best`), Lobsters
(`lobsters`), Kagi's Small Web (`smallweb`), Bear Blog's trending posts (`bear`), RPG Planet (`rpg`)
and blogroll.org's newly listed (`blogroll`).

Others keep to a subject, which the picker shows beside each, so typing `philosophy` after
`Space b` lists only those. Programming: Lobsters' tags (`programming`) and Kagi's Small Web
(`small-programming`, `small-tech`). AI: Lobsters (`ai`), Hacker News stories with 150 points
(`hn-ai`), Kagi (`small-ai`). Philosophy: Lobsters (`philosophy`), Aeon (`aeon`), Daily Nous
(`dailynous`), 3 Quarks Daily (`3qd`), Kagi's essays (`small-essays`). Jewish: The Lehrhaus
(`lehrhaus`) and the Jewish Review of Books (`jrb`).

`:browse hn` (or `:hn`) fetches Hacker News's front page as a list of links to look through, and
`:browse lobsters` does the same for Lobsters. `Enter` reads a link's page here and `q` comes back
to the list, `o` opens it in the browser, `y` copies its address, `a` subscribes to the blog it's
on, and `r` fetches the list again. A list's lines are always numbered from the cursor's, to jump by with
`5j`. Nothing of a source is subscribed to, kept, or put in the
outline. In a page opened from the list, `:browse` with nothing after it lists what else that
page's blog has, `q` comes back to the source, and `:add` subscribes. `:browse <address>` looks
through any site's feed the same way.

A `[[source]]` in `feeds.toml` adds one of your own, and `[browse]` says what to leave out of
every source's list:

```toml
[[source]]
name = "zig"                 # what :browse takes; the title in small letters with none
title = "Lobsters: Zig"
url = "https://lobste.rs/t/zig.rss"
topic = "programming"        # shown in the picker, to narrow by

[[source]]
lobsters = "rust, plt"       # stories under any of these Lobsters tags

[[source]]
hn = "talmud OR torah"       # Hacker News stories a search finds
points = 20                  # with this many points or more; 30 with nothing said

[browse]
mute = ["election", "white house"]
queue = ["philosophy", "jewish", "zig"]   # subjects or sources; every subject with nothing said
```

`:queue`, or "For you" at the top of `Space b`, is one list made from several sources: the eight
newest links of each, dealt out in turn so none crowds the rest. Left out are muted links, links
opened from any source before, and links to blogs already subscribed to.

`+` on a link likes it and `-` doesn't, in a source's list, in the outline and while reading; the
same key again takes it back. A link that wasn't liked isn't offered by the queue again. After
eight ratings, with some of each kind, the queue is ordered by them: what they speak for first,
what they speak against last, and the rest as it was dealt. What they go by is the site a link is
on and the words of its title, counted and nothing more, so `:why` can say it in a line: "liked 0
of 4 with “election”, 0 of 4 from example.com". Nothing is hidden by a rating but the link
it was given to.

A link with a muted word or phrase in its title is left out, and the count of those is shown.
Only whole words count, in any case: `trump` leaves "A trumpet lesson" alone. A blog looked
through by its address is shown whole.

`:try <address>`, or `t` on a link in a source's list or a site in `Space e`, subscribes on
trial. The blog is in the outline like any other for three weeks, marked with the days it has
left. If one of its posts is opened after the first day it stays, as a subscription like the
rest; if none is, it's unsubscribed from without a word. `:keep` on it ends the trial early, and
`:unsubscribe` does the other. In `feeds.toml` a trial is `trial = true`.

A first key that waits, `Space`, `g`, `z`, `]` or `[`, is shown what can follow it after a
moment, in a window at the corner. The `:` line is a window in the middle, with the commands that
match what's typed listed under it, and after `:browse` or `:set` what those take. `Tab` and
`C-n` go on through the list, `S-Tab` and `C-p` back, each put in the line as it's chosen. Three
letters of a command's name are enough to run it when no other begins with them.

`Space e` (or `:elsewhere`) lists the sites your blogs link to, counted from the posts already
fetched: first those more than one blog links to, then those found to have a feed, then those
linked from posts you read. Under each is the newest post that links there. `Enter` lists what the
site has lately, to look through as any source; `p` reads the page that was linked to; `a`
subscribes; `d` passes the site over for good. Subscriptions aren't listed, nor reference works,
shops, code hosts and social networks. Each time it's opened, up to forty sites not yet looked
at are looked at for a feed behind the list, and one with none is dropped.

A blog's blogroll is the same recommendation made on purpose, and what it lists is in `Space e`
too, with what the blog says of each under it. Each subscription's front page is looked at for
one, once a month: a file it names with `rel="blogroll"`, or a page it links to as its blogroll,
read as OPML, as JSON, or as a page of links to other sites.

`:search <words>` lists every post that has the words, in its title or its text, the best match
first, with the line that matched. `/` in the outline narrows it by the titles of blogs and posts.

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
remembers its place and shows a post's pictures, a cursor to follow links and look words up with,
`feeds.toml`, and the full text for feeds that only carry summaries. What's next is in the [issues](https://github.com/gabrielgellner/vimreader/issues).

## Licence

GPL-3.0-or-later. See [LICENSE](LICENSE).
