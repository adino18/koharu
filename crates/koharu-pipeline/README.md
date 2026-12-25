# koharu-pipeline

Koharu's models, run over a project's pages.

One click runs every stage on every page, and every stage also runs by hand on
a page, a block, or a painted area. The app's buttons, its canvas, and the
agent all start runs the same way. Where it follows an established product, it
cites it; the links are under [Sources](#sources).

## Goal

A run does what it was asked, on what it was given, and writes the scene's
own fields, so a new model for a stage writes what the old one did. Nothing
reruns because something it read changed, and a run decides that a page needs
no work only when it's asked to skip what's done.

## 1. Requests

A request is a target, a set of stages, whether to skip what's done, and
optionally settings for that run only.

| Target | Stages | For |
|---|---|---|
| the project, or some pages | any of detect, recognize, inpaint, and translate | one click; detection again with new thresholds |
| some blocks | recognize, inpaint, and translate | reading a block you drew; translating again after fixing a line |
| painted areas, on one page or several | inpaint, with an optional prompt, onto a new raster, a raster or a clean-up it names on their one page, or the layers that show there, under the lettering | the remove brush, as Photoshop's Content-Aware Fill [Photoshop Content-Aware Fill] and Generative Fill [Photoshop Generative Fill] fill a selection; clearing [what repeats across pages](#content-repeated-across-pages) |

- **A run starts fresh** unless it skips what's done. It runs every stage it's
  given on everything it names, replacing what's there.
- **A run that skips what's done** goes on with an unfinished chapter: on the
  project or pages, each stage runs only on the blocks missing its result as
  the project is when it's asked, so finished and hand-edited blocks stay as
  they are. A page with no such block has no job for the stage, and a run with
  no job ends at once.

  | Stage | Done |
  |---|---|
  | detect | the page holds a panel, a balloon, or a block; a raster, which repairs are painted on, isn't one |
  | recognize | the block has a source text, typed or read, or was read as nothing |
  | inpaint | the block's clean-up holds a pixel |
  | translate | the block has a translation that isn't blank into the run's target, or one the user typed, or gave its text back unchanged in that target |

  What a stage could do nothing for isn't left either: a locked block, one
  with no frame to read or no mask to clean, or a page without a scan. A page
  still to be detected takes every later stage it's given, on whatever blocks
  are found, and a block still to be read is translated after. A page
  detection found nothing on is looked at again.
  `stages_left` tells what such a run would do on each page, for the app to
  list its pages by.
- **A stage never runs another.** A stage with nothing to do, such as
  recognition on a page of artwork, does nothing, and that isn't a failure.
- **A model can overwrite anything,** the user's own edits included, and undo
  is the way back. A lock is the exception: no stage writes a block that is
  locked or in a locked layer, and detection leaves a locked layer with the
  panels and balloons holding it, and adds no second block over a block it
  leaves.
- **A request that can't run fails at once**: no stages, detection on blocks, a
  stage other than inpainting on an area, skipping what's done on blocks or
  areas, areas of several pages onto one layer, or a page or block the project
  doesn't hold.
- **What a run told** is kept in order as it's told, the last event saying how
  it ended, so a caller that looks late still sees everything, as ComfyUI keeps
  a prompt's history [ComfyUI routes].
- **Each run is traced**: a span from its queuing to its end, under whatever
  asked for it, and one for each page stage while it runs.

## 2. Stages

Each stage reads a page, runs its model, and writes its results as one undo
step per page, labelled with the stage's name. A stopped run writes nothing
more. Only a stage knows its models.

The scan a stage reads is the page's with its bottom raster over it, where
repairs to the scan lie. A site's mark cleared onto it is then neither
detected nor read, and no clean-up brings it back. What was cleared where a
clean-up or another raster shows went onto that instead, and is on the scan
still, so a mark is best cleared before its page is run.

| Stage | Default model | Reads | Writes |
|---|---|---|---|
| detect | Koharu Layout HighRes, and YuzuMarker.FontDetection with `detector.style` | the scan | panels, balloons with outlines, and blocks in reading order, in place of the ones there and over the page's bottom raster, where repairs to the scan lie; each block's source frame, tilt, direction, and mask, and with `detector.style`, the kind of face its text is lettered in |
| recognize | Manga OCR AR | the scan inside each block's source frame, with other blocks' glyphs blanked | the source's wording and its language |
| inpaint | LaMa | the scan, each block's mask, its balloon, and its panel; for areas, the page as drawn without its lettering | the block's clean-up under its mask; for areas, that part of the raster or the clean-up they name, whose mask opens there, of each layer that shows there, or of a new raster limited to them by a layer mask |
| translate | Index-Translate 9B | the page's sources in reading order, and with vision the scan | each block's translation: wording, language, and placement |

Every stage also records its C2PA action on the layers it wrote, and detection
its scores in its own namespace. Detection records each source's size, line
width, ink as its fill, and outline as its stroke. Lettering over art is
outlined, such as in white around black, and the outline, the tone that lies
all around what it encloses, isn't its ink: on 28 pages of four works, at most
half of plain lettering's ink lies so around its counters.

With `detector.style`, detection also reads each text's and sound effect's
face: how likely each
kernel of CJK font is,
such as antique, gothic, rounded, or mincho, the probabilities of
YuzuMarker.FontDetection's 6,150 fonts summed by the kernel table published
beside its weights, and its glyph stroke over its size, both in its own
namespace. On 318 crops of Manga109 the port's kernels came within 0.001 of
PyTorch's in BF16, median, and the likeliest agreed on 314. It reads each
lettering in five crops, its box with 0, 3, 7, 12, and 20% more on each side,
and keeps their mean: YuzuMarker trains on 7%, and its reading moves with the
margin. On Manga109, moving one crop's 7% to 3% or 12% changed the style
placed for 8% of balloon texts, 17% of free texts, and 18% of sound effects,
and the mean of five for 1%, 4%, and 2%.

There's no typesetting stage. Placement puts a translation in its room in its
balloon, or in its source's frame when it's free or a sound effect, and fits it
`best`, so resizing a balloon reflows the text. A balloon text's room reaches
half the page's size past the lines splitting the balloon among its texts,
which aren't drawn, so within a three-quarter margin its letters keep a quarter
of their size off them: a short text whose share narrowed away from the
balloon's side fitted only at its wide end. It gives the translation its
source's kernel, as Japanese editors letter each kind of line in its own kind
of face [Manga font kinds], whose style Settings or the project sets, and
nothing else of its font:

- A balloon is a box when four-fifths or more of its outline, simplified to
  within a fiftieth of its diagonal, runs within 10° of horizontal or
  vertical. Narration and monologue sit in boxes, one or two run together,
  often in a face of their own, where speech balloons curve and a shout's
  spikes run diagonal. In chapter 119 of Tensei Goblin, 22 of the 28 balloon
  texts read as mincho, its narration, sat in boxes, against 1 of the 36 read
  as antique and none of the 10 gothic shouts.
- A source's reading is first multiplied by the square root of the mean of
  the project's other readings of its kind: texts in speech balloons, texts
  in boxes, texts outside both, or sound effects. A reading the crop swings
  then doesn't stand alone.
- A text or a sound effect takes the likeliest kernel of its likeliest group,
  the scene's, when that group's kernels sum to 0.6 or more, as detection
  splits a face among the kernels of its look; else, or with none read,
  antique.
- A text in a speech balloon that this places as antique or mincho takes the
  project's dialogue face of the two instead, as a book keeps one face from
  balloon to balloon. The font network knows 21 antique fonts against 1,189
  mincho ones and reads antique's kana as mincho, so one book's dialogue would
  otherwise change face from line to line: in Dorohedoro's first volume, 117
  of 150 pages mixed the two in their balloons. The face is mincho when five
  or more of the dialogue's kanji-heavy texts, those whose Han is 40% or more
  of their Han and kana, read as the mincho kernels at 0.7 on average.
  Antique sets its kanji in gothic, so on Manga109 the books in mincho read
  0.92 and 1.00 and those in antique 0.26 at most; otherwise it's antique. A
  text placed in any other face, such as a gothic shout or a rounded thought,
  and a box's or a free text, keeps its own.
- The mincho group takes 0.995: antique kana with gothic kanji, the commonest
  dialogue face, often reads as it past 0.9, as the font network knows few
  antique fonts. On Manga109 that letters 87 of 91 mincho texts as mincho and
  27 of 48 antique ones, where 0.9 lettered all of both. Kana alone can't tell
  mincho, fangsong, kaisho, or textbook from antique, so a source with no Han
  character counts them as antique.
- A source whose stroke is 1.3 times the median of the dialogue's or more is
  set at weight 700, as a shout's heavy face is. The dialogue is the texts in
  speech balloons read as antique or mincho, or every text outside them when
  none is in one:
  the project's, not a page's, as a page of mostly monologue would weigh
  rounded gothic as its dialogue.

- **Size.** A letterer keeps one size for a page's dialogue [Manga balloon
  basics]. A page's is the median of the largest its texts' rooms hold in whole
  words, measured with the renderer, whatever its sources' own: its texts in
  balloons, or every text when none is in one, as a running head's or a title's
  widened frame holds far more than a balloon: two had set a page's one
  balloon text past it at nearly three times its source's size. A text that
  would draw smaller is brought up to it as far as its room allows, and one that
  fits larger stays so: small text can't be read, and a large line in a large
  balloon is a shout. One whose lines would span under half its room across
  them at that size grows toward its source's size, as large as the balloon
  holds up to it within an eighth of an em of its border, and when its lines
  still span under half the balloon, past the border until they span half or
  reach the source's size: a word as wide as a narrow balloon left it mostly
  empty, where the original shouted, and its source's size whole overfilled
  tall balloons whose lines it multiplied. Of a chapter's 92 balloon
  texts, those that looked empty spanned at most 0.38 of their rooms, the rest
  0.59 or more. A run on some blocks measures the page's other translations
  too.
- **Margin.** A balloon's text has a letter's width of air [Comicraft glossary].
  One under the page's size has as much of it as holds that size, down to three
  quarters, and one its balloon holds at only about the page's size narrows it
  the same way until it draws 15% larger: half held text 15 to 17% larger but
  set letters against the border, where a line height of 1 rather than 1.2 gives
  2%.
- **Free text.** A vertical source's column holds a word or two of a horizontal
  translation, so its frame widens until it holds the page's size, or a sound
  effect's its source's when that's smaller: along the lines to two and a half
  times its width but not past its longer side, then across them to three lines,
  in its panel and off the page's other texts and balloons. Without that limit a
  text covered a face beside it. A margin narrows and a frame widens as far as
  they may before a word is hyphenated to reach the size.
- **Overflow.** A balloon's text its room still holds under nine tenths of the
  page's size, as a word wider than a narrow balloon leaves it, keeps the size
  and runs past the balloon, above and below it rather than past its sides,
  centred, hyphenated as far as that keeps it nearer, and outlined as text on
  art is: smaller text stands out among its page's more than text past a
  balloon's edge. It stays on the page and out of other balloons. A free text
  doesn't run past its frame, as one still small in its widest, such as a
  chapter's subtitle under its title, is a smaller text.
- **Clear of each other.** Last, a free text, a sound effect, or a balloon's
  text running past it or lifted to its source's size shrinks as far as keeps
  its lines, grown by an eighth of its size, off the other texts' lines, and off
  the sources of blocks drawn later that aren't in a row with its own, whose
  clean-up would hide a letter. A tilted line counts as short boxes along it:
  one box around it bounds far more than its letters. Sound effects shrink
  first and then free texts, each the largest first, so a balloon's text keeps
  its size. A free text or sound effect shrinks to half, or to the page's size
  when that's less, as a quarter drew some at 2 to 4 pixels; a balloon's text
  shrinks back to what its room holds or the page's size at most.
- **Moved.** A free text or sound effect that would shrink under three quarters,
  or that no size clears, takes the size and place that change it least, moving
  by its own length counted as halving: no further than that past its frame, in
  its panel, and out of balloons it isn't in. They go smallest first, so a large
  one stays where the small ones over it leave it. A sound effect with no such
  place takes the size covering least dialogue. The drawing isn't read, so a
  moved text can lie on a face. On 5,045 pages of nine works translated into
  Vietnamese this left 14 of 620 pairs of texts covering each other.
- **Stacked.** A balloon is split as its originals lay, in columns for vertical
  text. Where a share holds a text under four fifths of the page's size, its
  texts go one above the other in reading order instead, each with the height
  its words need and no larger than its share holds, if the smallest gains by
  it. A remark written across the edge of a balloon holding other texts is a
  free text, as its share of the balloon would be its narrow source box.
- **Not too large.** A free text fills its frame up to a quarter over the larger
  of its source's size and the page's, and is set at that size past it: a word
  in a tall column had filled it at three times the dialogue's.
- **Placed again.** `refit` finds a page's translations that cover each other,
  or draw under three fifths of the page's median and four fifths of their
  source's size, or outside a balloon over twice both, and places only those
  again, in the style they have, without a model. A page it leaves with as many
  in trouble stays as it was.
- **Lines** are centred, or in Japanese and Chinese started together at the top
  or the left, as JLREQ aligns a line to its head [JLREQ].
- **Fill and stroke** are its source's, the stroke's width in proportion to its
  size, at most an eighth of it, as a sound effect's measured outline scaled to
  a size read small from its source had come to a third. One whose source has no
  outline gets a stroke, black around a light fill and white around any other,
  which keeps it legible on art, tone, or a balloon's border: a sound effect a
  sixteenth of its size, and a text an eighth, in a balloon too, where lifted
  and overflowing texts had lost their letters on tone. On paper of the stroke's
  colour it can't be seen, and looking for low contrast under the text missed
  one over foliage and those crossing a panel's border; placement doesn't read
  the page's pixels.
- **Direction.** It's vertical only when its source is and the target is
  Japanese or Chinese; any other language runs horizontally, turned by its
  source's tilt.

## 3. Inpainting

A block's mask reaches 3 pixels past its glyphs by default, or slivers of letter outlines
stay outside it, but never into another lettering's box, where its clean-up
would cover the neighbour's translation. A glyph two masks take in is the one's
whose box is nearer it, and the smaller box's inside both, or it would be in
neither.

Most lettering sits on plain paper or a gradient, which a fill rebuilds
exactly without a model call, so the model comes last. Each lettering's
surroundings are read on a ring of unmasked pixels just past its mask, inside
its balloon or panel, and the first tier that can rebuild the ring fills the
mask:

| Tier | When | Fill |
|---|---|---|
| one colour | every ring pixel, in its balloon or not, is within 16 levels of their median; or the ring is within 10 levels of its median on average, with no pixel 64 away | the median |
| a smooth background | the same, after a plane fitted to the ring | Telea's fast marching, ported from OpenCV [OpenCV inpaint] |
| the model | anything else: lettering crossing its balloon's outline, a line or art against it, screentone, or a ring too small to read | the inpainting model |

The second is read again around each separate piece of the mask, since
detection can mask a stray piece on other paper or on a balloon's line. What of
a piece is past its balloon's outline, or is a line or art that goes on outside
the mask, is left to the model.

The model redraws in windows at the page's own scale, each lettering with 256
pixels of context around it, merged with the windows it overlaps while the
merge stays within a megapixel. A window never spans two panels. An edit model
draws a window past a megapixel, around one large lettering or area, at a
megapixel, and its redraw is scaled back.

| Inpainter | Redraws | Takes a prompt | Keeps |
|---|---|---|---|
| LaMa | the mask | no | the mask's pixels |
| FLUX.3 Klein, Qwen-Image 2.1 Turbo and Uncensored, Ideogram 4.6 dev | the whole window, edited with the window as its reference, the way the models' makers publish editing, since none ships inpainting [FLUX.3 Klein] [Qwen-Image 2.1] [Ideogram 4.6] | yes: an area's own, or else the settings' | the window, its colours matched to the original's away from the mask: a block the part within 256 pixels of its lettering, an area all of it |

What a model keeps shows through the mask, as Photoshop keeps a Generative
Fill result whole on its layer, under a layer mask the user can paint to show
more of it [Photoshop combine variations].

### Content repeated across pages

A site's mark, a logo, or a running head comes back on page after page.
A `Search` finds what an area marks on other pages, a page at a time, and a run
on the areas it gives clears them, each the marked one moved and scaled to its
match, so
stopping, progress, and undo are a run's. Several pages' areas are a batch, in
line behind the runs on blocks and on one page's areas.

- **Told by its look, never its place alone,** as the same place on a page
  without the mark holds art. A page is compared with the mark by zero-mean
  normalized cross-correlation, on gray: at every position, or only near the
  place it was marked at, where most marks are laid.
- **At the same place** each page has one place, recognised or not, and it's
  the user's to clear one that isn't. It's as far from the page's nearest edges
  as the marked area is from its own page's, or from the middle when that's
  nearer, as a running head is, and the mark is looked for within a sixtieth of
  the page's width of it, 25 pixels on 1,500: 40 found no more of pages cropped
  by up to 14 pixels.
- **Lighter or darker alike** there: the mark is compared in cells of 14 pixels,
  and what counts is the mean of their squared scores. Gray lettering half
  through art is darker than its white and lighter than its black, so its cells
  disagree and cancel out in one score. Over a whole page cells agree by chance
  somewhere; at one place they don't, so 0.33 and 10 over the square root of the
  telling pixels' number is enough. On 37 drawn pages the corner mark scored
  0.57 or more on all 20 other pages it lies in the corner of, where 0.46 is
  enough, a piece of the mark itself, laid a little off on another page, 0.41,
  and anything else 0.37 at most. On 672 synthetic pages, half of them with
  see-through marks, 464 were recognised, 156 of the 336 see-through and 37 of
  96 redrawn a size smaller, where the whole page's search found 337, 53, and
  11; none of 4,800 comparisons with pages without the mark was wrong, and at
  0.28, which recognised 500, two were.
- **By detail,** each pixel against the mean and deviation within 5 pixels of
  it. On the gray itself a dark box matched dark figures and panels' corners,
  up to 0.77 where the mark itself, half see-through, scored 0.69.
- **By what tells its place.** Screentone and a straight edge look the same a
  little further on, so matching them says nothing, and pages are full of both.
  Whatever of the mark is 0.8 alike to itself 4 to 12 pixels away is left out,
  so tone marked along with it does no harm.
- **What's compared** is the marked pixels with 3 around them, since the magic
  wand marks one colour, and what sets it apart is its edge.
- **Reduced, then at full size.** The page and the mark are shrunk until
  comparing them all takes 650 million pixels at most, or to a quarter, and the
  likely places are looked at again at full size, a reduced pixel each way.
- **A match** anywhere on a page scores 0.36 and 6.8 over the square root of the telling pixels'
  number, as fewer of them agree more by chance: 0.44 for 7,000, 0.58 for
  1,000. It was measured on 37 drawn pages with a boxed name, and on 312
  synthetic ones, saved as JPEG at quality 55 to 85, with 13 marks over light
  and dense art, marked closely, loosely, on paper, and with a lot of
  screentone. The constants were set on some of the marks and checked on
  others. Of 704 places an opaque mark was on, 684 were found, where the gray
  alone at 0.5 found 493 and 2,232 wrong ones. None was wrong: a mark of 60 by
  26 scored 0.58 or more and what wasn't it 0.54 at most, and any other 0.42 at
  most.
- **What isn't found** anywhere on a page. Lettering at 43 to 55% over changing art was found on
  no page, though a box at 55% was on all. On pages of one width, a mark
  redrawn with its letters a size smaller, 4% narrower, scored 0.23 to 0.33.
  An area marked so wide that it would run past a page's edge isn't
  looked for there.
- **Another width** is searched for the mark at its own size, as a site lays one
  size on every page and a double page is drawn at a single one's scale, and
  at the page's, as a page resized with its mark has it. It's searched at 3%
  either side of the page's scale too, since a mark drawn anew for each page
  has letters a little off it; what's cleared there reaches 3% further.
- **Several matches** on a page each count, those within half the mark's size
  of a better one with it.
- **As the page is drawn** without its lettering, which is what an area is
  filled over. Whichever layer took an earlier clearing shows there, so what
  was cleared isn't found again, and neither is a mark a clean-up hides.
- **A plain area,** with fewer than 200 pixels that tell its place, can't be
  told by its look: paper, screentone, or a line. Only its place can be cleared.
- **Restored later.** History keeps 20 steps and goes when the project closes,
  so each layer a clearing writes on, the bottom raster or a block for its
  clean-up, keeps the pixels from before and those written over them under
  `koharu.cleared`. `restore` puts the first back wherever the second still
  show, so what was painted or inpainted since stays, and removes the raster
  added for it once that's empty. Where a later clearing wrote over an earlier
  one, restoring the earlier gives the later its pixels from before, so they're
  restored in any order. A clean-up made again drops its record, and the Remove
  brush its stroke's part of one, as on paper much of what either draws is what
  the clearing left; a painted stroke is told apart only by its pixels. A page
  is restored whole or, with one of those layers locked, not at all.
- **Not on a layer of its own,** which restoring could just remove: a block
  draws its clean-up and its translation as one, so nothing over the one lies
  under the other, and the pixels a clean-up had would be kept apart anyway.

## 4. Translation

Translation is a turn per page in page order, and translating blocks is a turn
of their page. `translator.pages` lets a turn take a few pages in a row instead.
Each turn goes after a history of the project's earlier pages as
they are now: each page's texts that have a translation into the target, typed
or the model's, and those translations as its answer. A name the user fixes is
what the model reads from the next page on, and reopening the project, or
changing the model or the instructions, loses nothing.

- **A page** is its unlocked texts as a JSON object keyed by reading order, and
  the answer must keep the keys and leave no text blank. One still without such
  an answer after it's asked again fails.
- **A turn of several pages** is their texts numbered on as one object, and
  each page is written as its own undo step. The turn waits until every page of
  it is read, and doesn't reach over a page with blocks that the run leaves
  out, whose texts the later pages' history would hold. It sends the history
  once where its pages would each send it. Without an answer it isn't asked
  again: which page was at fault isn't known, so each gets a turn of its own,
  and only those that still get none fail.
- **A page that got no answer** is asked again by why:

  | Why | Asked again |
  |---|---|
  | its answer is broken or misses a key | once, told what's wrong |
  | its answer copies the page before's for different texts | once, without the history it copied |
  | its provider blocked it, or its answer, for its content | once, without the history, which may be what's blocked |
  | it doesn't fit the model's window, or a model that doesn't say its window cut its answer off | once, with the older half of the history dropped |
  | its answer leaves a text blank, as when a sentence split over balloons ends sooner in the target | once as it was, or a local model as below |
  | a local model's answer was cut off, as one that repeats itself is, or leaves a text blank | twice, at 0.4 and 0.8, as Whisper falls back [Whisper]: greedy, it would come out the same |
- **A text given back unchanged**, such as a copyright line, keeps its own
  lettering: its clean-up is hidden and it gets no translation. The layer
  records the text and the target, so a run that skips what's done doesn't ask
  again.
- **Vision** shows the model the scan, 1,280 pixels on its longer side, ahead
  of the texts; a model that reads no images goes without it. **Reasoning** lets
  it think first, and the answer is held to the schema once the thinking ends,
  at the model's own level unless set, or off. On 16 pages with Index-Translate
  9B, neither read better and both cost time, so vision is off and reasoning the
  model's own unless set.
- **The history** holds each page's texts and translations, not its image or
  the model's reasoning, and starts where it started for the page before, so a
  local model reuses what it read. It leaves out a text whose translation writes
  a name otherwise than the glossary: with earlier pages that did, Index-Translate
  9B wrote their spelling in 16 of 16 texts, and without them the glossary's in
  all 16.
- **The system prompt** is Index-Translate's structured-data template
  [Index-Translate] in English, fixed, naming the target by its plain English
  name from CLDR [CLDR]. It keeps the JSON the answer is parsed by, which a
  user's edit could otherwise drop. The user's instructions, in any language
  and form, follow it as written, and then the glossary the app gives for the
  open project, as Index-Translate's constrained translation gives terminology:
  whole on every turn, so what a model or a provider keeps of the prompt serves
  the next.
- **A full history** starts again from as many of the newest pages as a
  compaction keeps, and it does so for the first page translated after the
  project opens. Its tokens are counted by how the provider counted the last
  request against rig's estimate, which undercounts Japanese and Chinese.

## 5. Running

- **Models** load the first time a stage needs one, on the one thread that owns
  them, so each load sees the memory actually free. Nothing is unloaded to make
  room: a model that doesn't fit fails, naming the free memory. A model leaves
  when the settings switch away from it, when asked, or when the pipeline ends.
  One no setting uses, which a run brought as Generative Fill's does, leaves
  five minutes after a run last ended, as Ollama keeps a model five minutes
  after its last request [Ollama keep_alive], so filling again doesn't load it
  again.
- **One call at a time** on that thread, so peak memory is every loaded model
  plus the largest working set, and running out never depends on timing. A
  local language model decodes on its own thread beside it, taking turns on the
  GPU with stable-diffusion.cpp's models on CUDA, and with every model on ROCm.
  So does PaddleOCR-VL, which llama.cpp runs too.
- **Pages in flight.** Up to three: one reading its input, one on the model,
  and one writing its result.
- **Order.** A run is a graph of its pages' stages: detection before a page's
  other stages, recognition before its translation, and each page's translation
  before that of the next page that has one, or of the next turn's pages, which
  are ready together. Runs on blocks or on one page's
  areas go first, then runs on pages or on several pages' areas in the order
  they came, so an interactive run goes ahead at its next model call.
  Recognition takes up to eight pages waiting for the same model at once;
  PaddleOCR-VL, which takes longest, reads them one by one and writes each as
  it's read.
- **Failure.** A page the translation model blocks, can't fit, or answers with
  nothing it can take, fails alone: it's named with the reason, and the run goes
  on. Any other
  failure would come again with the next page, so it ends its run, a panic
  included. What it finished stays. Stopping is the same without the error, for
  every run, and cuts short a diffusion model's redraw under way.

## 6. Settings

The section fails to parse when a threshold isn't between 0 and 1, the dilation
isn't a whole number of pixels up to 255, the target is a language CLDR doesn't
name in English, or a turn's pages aren't 1 to 20.

| Key | Default |
|---|---|
| `detector.model` | `koharu-layout-highres` |
| `detector.onomatopoeia` | `false`, which keeps none, as a threshold of 1 does, since the model keeps only scores above it |
| `detector.style` | `false`, which loads no font model and letters every text in antique |
| `detector.dilation` | 3 pixels |
| `detector.thresholds.text`, `onomatopoeia` | the model's own; balloons and panels always take the model's |
| `recognizer.model` | `hayai-ocr`, or `manga-ocr-ar`, `baberu-ocr` or `paddle-ocr-vl` |
| `inpainter.model` | `lama`, or `flux3-klein`, `qwen-image`, `qwen-image-uncensored` or `ideogram-4.6` |
| `inpainter.fill` | `flux3-klein`, or another inpainter, the one Generative Fill's bar picks and keeps, as Photoshop's Generative Fill keeps its own model [Photoshop Generative Fill] |
| `inpainter.prompt` | asks the model to remove all text and keep everything else, for a run that brings none |
| `translator.model` | `koharu/index-translate-9b` |
| `translator.target` | `en` |
| `translator.instructions` | none |
| `translator.vision` | `false` |
| `translator.reasoning` | the model's own, or `off` or an effort level, one word |
| `translator.pages` | 1 page to a turn |

Manga OCR AR is CC BY-NC-SA 4.0, so a user who picks it is held to
non-commercial use. Ideogram 4.6 dev is under Ideogram's Non-Commercial Model
Agreement, which allows commercial use only below 1 million US dollars in
annual revenue. Telea's port keeps OpenCV's BSD-style license, so this
crate's license is `MIT OR Apache-2.0 AND BSD-3-Clause`.

## Sources

Read in November 2026.

- Adobe: [Photoshop Content-Aware Fill], [Photoshop Generative Fill],
  [Photoshop combine variations]
- Editing models: [FLUX.3 Klein], [Qwen-Image 2.1], [Ideogram 4.6]
- [ComfyUI routes], [Ollama keep_alive], [OpenCV inpaint], [CLDR], [Index-Translate], [JLREQ], [Whisper]
- Lettering: [Manga balloon basics], [Comicraft glossary], [Manga font kinds]

[Photoshop Content-Aware Fill]: https://helpx.adobe.com/photoshop/desktop/repair-retouch/remove-objects-fill-space/adjust-content-aware-fill-settings.html
[Photoshop Generative Fill]: https://helpx.adobe.com/photoshop/desktop/create-open-import-images/create-images/edit-images-with-generative-fill.html
[Photoshop combine variations]: https://www.adobe.com/learn/photoshop/web/combine-variations-generative-fill
[FLUX.3 Klein]: https://docs.comfy.org/tutorials/flux/flux-3-klein
[Qwen-Image 2.1]: https://github.com/QwenLM/Qwen-Image-2.1
[Ideogram 4.6]: https://github.com/ideogram-oss/ideogram4.6/tree/8d4685de27e2ba222dee8c757842c923f4cbb67d
[ComfyUI routes]: https://docs.comfy.org/development/comfyui-server/comms_routes
[Ollama keep_alive]: https://docs.ollama.com/faq
[OpenCV inpaint]: https://github.com/opencv/opencv/blob/fe38fc608f6acb8b68953438a62305d8318f4fcd/modules/photo/src/inpaint.cpp
[CLDR]: https://cldr.unicode.org/
[Index-Translate]: https://huggingface.co/IndexTeam/Index-Translate-9B
[Manga balloon basics]: https://www.linkedin.com/pulse/manga-lettering-balloon-basics-phil-christie
[Manga font kinds]: https://manga.jp.net/knowhow/150924font/
[Comicraft glossary]: https://balloontales.com/?p=418
[JLREQ]: https://www.w3.org/TR/jlreq/
[Whisper]: https://github.com/openai/whisper/blob/86098128c0b4f24f0e2aa2994de830614b474227/whisper/transcribe.py#L184-L224
