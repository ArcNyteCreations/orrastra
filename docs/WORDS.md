# Words

What the names in the code mean. Whoever writes or reads this code, person or AI session, goes by it: a name that points the
wrong way costs a reader more than no name at all.

## Rules for a new name

1. Blender's word for what Blender has. Otherwise the usual word of the trade (`TextField`, `Camera`, `Buffer`).
2. One word, one meaning in the whole repo. Before a new public name, search for it. If it is taken, say more (`NodeCard`).
3. A name says what the thing is or does, not what it is like. If a line of comment is needed to guess it, find another.
4. A changed meaning needs a changed name, in the same pull request, and a changed line here.
5. Rename only what misleads or says nothing. Names below that are merely unusual stay; they are used the same way everywhere.

## Words with one fixed meaning

| Word | Means | Not |
| --- | --- | --- |
| card, `gpu::Card` | The graphics card | A node in the node editor: that is a node card, `core::NodeCard` |
| field, `crates/field` | A shape given as distances to its surface | Where text is typed: `ui::TextField` |
| recipe, step, seam | A shape as solids added and cut in order; one of them; the rounding or bevel where two meet | |
| node type, `scene::NodeKind` | What a kind of node is: sockets and settings | `scene::Kind` is the type of one setting |
| object, `scene::Object` | A shape in a place, with an origin; or an empty, without a shape | The node that makes the shape |
| id, label | What everything inside goes by, and never changes; what people call it. `name` in a function's inputs is an id | A file's name |
| light, `nodes::light::Light` | An object that shines, and what its node says of it: color, watts and form (`Shines`). On screen always *Light*, as in Blender | `render::Lamp`, one that the picture engine asks |
| `nodes::light::Measure` | What the strength of a light is shown in, and how many of each unit make one of what is kept | `Unit`, how any number is shown |
| reads, `Scene::reads` | Of a setting: it changes something while the others are as they are. One that isn't read doesn't show | |
| origin | The point of an object that stands at its location. It turns and scales about it | Where something came from |
| transform, `scene::Transform` | An object's location, rotation, scale, delta and origin, as they are written down. A matrix, `scene::Matrix`, is the same worked out | The node type of the old app, `field_transform` |
| frame, `Transform::frame`, `Places::frame` | Where an object's origin stands and how its axes are turned and sized: what its children go along with | The two frames below |
| world, `Places::world` | From the shape's own space to the scene | |
| sky, `nodes::sky::Sky` | All that is endlessly far around a scene: its light, its sun and what is seen behind everything. Blender says World | `Subject::sky`, the one color a path gets that meets nothing |
| smoke, `nodes::smoke::Smoke` | An object that fills its place with something that light goes through, more or less of it: smoke, steam, haze. Blender says Volume | `geometry::Smoke`, its numbers; the sum of light `SMOKE` in the engine |
| brick, `geometry::Brick` | 8 x 8 x 8 cells of smoke, with how thick it is at their corners | A block of data, `store::Block` |
| fire, `geometry::Fire` | Smoke that glows; in the code a cube of its cells that the engine takes for one lamp | A glowing surface, `Emission` |
| fog, `nodes::fog::Fog` | What lies over the whole scene, without bricks or an end | Smoke, which fills the place of its object |
| view transform, `color::View` | How light becomes color on a screen, by name: Standard, AgX. On screen and in files it is "View", as in Blender's Color Management | `render::View` and the 3D view: where the eye is |
| key, `scene::Key` | The value a setting has at a frame, and how it goes on from there | `nodes::Key`, which stands for a result |
| `scene::Channel` | The keys of one channel (see setting), with what changes the curve they make | A socket; a color of a picture |
| action, `scene::Action` | The channels of what moves together, as a record of its own. Objects and nodes say which one they use | `accesskit::Action`, what a screen reader asks for |
| in-between | How a curve goes from one key to the next: smooth, linear, constant and so on | |
| constraint, `scene::Constraint` | A rule that moves an object from where its parent and its own numbers put it | |
| target | What a constraint goes by | |
| driven | Changes by itself over time: has keys or an expression | |
| mover, `Scene::movers` | An object that can stand elsewhere, or be another way, at another frame: driven itself, or going along with one that is | |
| frames, `nodes::Outcome` | Of a result: the frames at which it is this same one | |
| bare | Of an object or node: as the scene has it, without what its keys make of it at a frame | |
| time, `scene::Time` | A frame, whole or not, and how many go by in a second | Time on the clock |
| picked, active | The objects or nodes that tools work on; the one of them other tools go by, whose settings show | |
| collection, `scene::Collection` | A group of objects and other collections. Moves nothing | A parent: what an object goes along with |
| active collection | The one new objects go into. None is the scene itself | |
| switch | One thing about an object or collection that is on or off: view, viewport, render, selectable, include | |
| row, `core::Row` | A line of the scene list. An object in two collections has two | |
| state, `core::State` | The scene, what is picked and what is on disk, at one moment. Never changes | |
| version | The number of a state. Two states with the same number hold the same scene | The file format, which is `FORMAT` |
| command | A tool as data: a name plus inputs. The one list is `core::commands()` | |
| ask, `core::Ask` | A command on its way to the scene's thread | A question to the person: that is a form |
| setting, channel | One value of a node, an object or the scene, `scene::Setting`; one number or switch of it, as scripts call it: `location.x` | `param` is what commands call both |
| unit | What a number is kept in, and what it is shown and typed in: `ui::Unit`. `scene::Units` is what one scene shows | |
| preference | One thing the person chose for this PC, `core::Preference`. In code never "setting": that is of a scene | `scene::Setting` only describes its value |
| person, local | The person's own folder, which they would take to another PC, and what belongs to this PC: `core::Folders` | |
| locked | A setting that nothing changes until it is unlocked. `lock_location` and the like hold only against tools | A lock in the code, `core::lock` |
| drag | One gesture of the hand, and one undo step, whatever it sent meanwhile | |
| tool, `tools::Tool` | What a hand does in the view with numbers of its own: move, turn, size. Runs as a `Drag` | A command, which people also find among the tools |
| follows, `tools::Follows` | How a number of a tool goes with the hand: out of a face, along an axis, by the wheel | `Plan::follow`, a plan going on to another scene |
| cut, `cut_*` | An outline taken out of a shape, or put on, as one step: the node `cut` and the command `draw_cut` | The command `cut`, which takes one object out of another |
| control point, `nodes::ControlPoint` | A point that a curve by hand is drawn by, with its handles, size and tilt | A point of a geometry |
| handle side, `nodes::HandleSide` | Which of a control point's two handles: the one before it or the one after | `field::Side`; a handle of a shape, `HandleKind` |
| outline | The line a cut or a pulled solid goes by, seen along its depth | `core::Outline`, a box or lasso that picks |
| band | A cut only along its outline, so wide | |
| pattern, copy | A step that does others again in a row, a grid or a ring: the node `pattern`; one place where it does so. Copy 0 is the step itself | A copy of an object |
| piece | What a cut took out, as an object of its own | A kit piece |
| loft, section, `field::Loft` | A solid through outlines one over the other; one of these, with its place, size and turn | A section of a document or a file |
| flow, section, `field::FlowSection` | A shape that is moved, sized and turned smoothly from height to height: the node `flow` and the command `add_section`; what it has at one height | `loft::flow`, the curve through the sections |
| ring, `field::ring` | The line all the way round a shape at one height | A pattern in a ring |
| cutter | What was cut with, without its place: outline, size, depth, edges | |
| hardware, `hardware` | Holes, screws, rivets, vents, panels and handles by standard sizes: one step on a face | The graphics card and other parts of a computer |
| kit piece, `kit_piece`, `core::KitPiece` | A part a person kept, to put it on faces: the step on a face; the file of it | `core::Kit` |
| stand, `field::Stand` | Where a face is now, and its axes: what a step that hangs on it goes by | |
| brush, `strokes::Brush` | All that a person sets for sculpting, painting or combing by hand | `ui::Brush`, which draws the window; the round pick of parts |
| stroke, `strokes::Stroke` | One press of a brush until it is let go, kept with the brush as it was then | `ui::Stroke`, a key |
| dab, `strokes::Dab` | One touch of the brush: where, how big, how strong, turned which way | |
| touch, `strokes::Touch` | The place of the surface under a place of the view | `scene::Touched` |
| layer of paint, `nodes::Layers` | Paint, a picture or a rule over the look of an object. Shows where its mask lets it | A layer of a material (`scene::Material`), which is matter with a thickness; the finals' layers |
| layer, `scene::Layer` | Matter with a thickness that lies on a material: paint, primer, varnish, oil | A layer of paint, which is a look over an object; a coat, the clear one that a look itself has |
| finish, `scene::Finish` | How the surface of a material was worked, such as brushed. It weighs nothing | A layer |
| on top, `scene::OnTop` | The two lists of what lies on a material, its layers and its finishes | |
| worn | How deep the surface of a material is worn away or scratched, in meters, through its layers from the top | |
| paint of an object, `scene::Object::paint` | The topmost of the layers that lie over its material, named by its node | The material, which is what it is made of |
| mask | Where a layer of paint shows, 0 to 1. A value like any other. In sculpting: how much a place is kept from the brushes, 0 to 1. Both are painted with the same strokes (`orrastra_paint::Laid`) | |
| channel of paint, `nodes::CHANNELS` | One thing a layer can paint, such as roughness | A setting's channel; a color of a picture |
| only, `core::Only` | The one channel of paint, or the mask, that a view shows without light. `view::Tells` is what that view asks of the engine | *alone*: only some of the objects are shown |
| texture, `nodes::Texture` | What paint has at each place, for each channel | The texture nodes of values, which give a color or a number |
| ground, `paint/ground.rs` | The surface in the object's own axes, with real lengths: what paint lies on | |
| laid stroke, `paint::Laid` | A stroke with all its dabs worked out, ready to be put on a surface | `strokes::Stroke`, which is what is saved |
| coat, `geometry::Coat` | What the strokes of one layer left on one shape, as formulas and the card read it. `paint::Gathered` is the same as it is worked on. One that *awaits* something stands for strokes that no surface has yet | A coat of lacquer: the channel `coat` |
| `paint::Ground` | Where a surface is, asked by whoever lays paint | The ground of `paint/ground.rs`, which is for formulas |
| grain, spots, drips, `geometry::RowMath` | The three kinds of chance that only paint uses | `Noise` and `Voronoi`, which are Blender's |
| sample, `strokes::Sample` | Where the hand was at one moment, with pressure and tilt | One path of light for each pixel, in `render` |
| share, `Dab::share` | What part of a stroke's strength falls to each dab, as they lie over each other | `store::Budget`'s |
| strip, `tools::Strip` | The settings of a command, one control each, for a tool that runs, the last thing done or a finished step | A part of a picture drawn in one go, in `view` |
| ring, `tools::Ring` | Eight commands round the pointer, and the last ones used | A row of copies all the way round |
| guide, `tools::Guide` | A line that a tool shows over the view | |
| grip, `Grip` in `window/grab.rs` | A point, an edge or a face under the pointer, as a click picks it | `navigate`'s `Grip`, the hand on a view |
| mark, `Mark` in `window/grab.rs` | How a lit or picked part is drawn | A held name of the scene, `History::marks` |
| mouth, `Ends::Open` | Where a cut opens into the air. The solid that cuts goes on a little over it | |
| dragged, `core::Dragged` | The newest command of the drag that goes on, and the state it began with | |
| answers, `core::Answers` | What a picture has to do with a drag: which change it was asked for, and up to which one its shapes go | |
| ahead, `nodes::Ahead`, `view::Parts::ahead` | What a node will show with other settings of one before it, worked out before the scene has them | `field::Eye::ahead`, the way a person looks |
| footprint, `shapes::Footprint` in `nodes` | What a cut or a piece of hardware covers of the face it is on. Only there does it look at the part | |
| hold, `tools::Hold` | What a tool took hold of when it began: objects, the point it goes about, their axes | `Hand`'s grip on a view |
| landing, `tools::Landing` | A place near the pointer that something can be put on, and which way is out there | |
| target, `core::Target` | A kind of landing: point, middle, center, face | `Camera::target`, what it looks at |
| crossing | A target: where an edge goes through a mirror of its shape or the work plane | Two crossing outlines |
| laid, `Landing::laid`, `Snapping::laid` | Taken to where it lies in the work plane | |
| side, `tools::plane::Side` | A picked point, edge or face as a work plane goes by it | `field`'s side of a solid |
| drop, `view::Fall` | Things go one way until they rest on something: `Faller` is what goes together, `Rest` how far, `Toward` which way | Dropping a file or a card with the mouse |
| base, `core::Base` | What of the moved thing lands | |
| axes, `core::Axes` | Which way X, Y and Z go for tools. Commands and Blender call it orientation | The lines through the zero point, `ViewLook::axes` |
| gizmo | The arrows, squares and rings of a tool over the view | A handle, which is a point, an edge or a face |
| grip, `tools::Grip` | One arrow, square or ring of the gizmo | `Grip` in `window/grab.rs`, a part of a shape |
| work plane, `Scene::plane` | Where moves stay and new shapes stand in place of the floor | |
| course, `field::Course` | An edge from end to end, with its middle or center | |
| pivot, `core::Pivot` | The point several objects turn and size about | The point a view turns about |
| hover | What a click would pick now | |
| region, `view::Region` | A part of the view: what is in a box or a lasso | |
| job | Long work on a worker thread. Never changes the scene itself | Work for the card |
| canvas, `core::Canvas` | Where the node editor's cards, wires, frames and notes lie | |
| plug, `core::Plug` | Where a wire goes into a card or comes out: a socket, or one place of an input that takes many | `scene::Socket`, which describes it for the type |
| group (of nodes) | Nodes that show as one card. Changes no result. Files say "net" | `NodeKind::group`: the family a type is listed in |
| asset, `scene::Asset` | A type of node that is made of nodes | |
| opened, `scene::Opened` | A scene whose assets are replaced by the nodes inside, to be worked out | A scene that was opened from a file |
| zone, `nodes::Zone` | The nodes between a start and an end, which run once for each piece or many times | |
| final, `core::Final` | One render into files, of a still or an animation, with a copy of the scene as it was. It has a folder, and never changes. On screen it is a "render" | The picture in a view, which is never done; `Progress`, how far a final is |
| video, `output::Video` | One file made of a final's pictures, or of pictures that are there. `output::Frame` is one of those pictures, read | The number on the time bar; `nodes::runs::Frame` |
| slot, `core::Slot` | One of the 8 places of the render window, with the picture of one final. On screen the same, as in Blender | The slot of an object, which holds a material |
| kept picture, `core::KeptPicture` | The light of a final's picture as the render window shows it, in a file of its own, with what it was made with. It comes while the final renders | The file a person gets; `render::Saved`, the sums |
| looked, `window::slots::Looked` | What one render window shows, and how: its slots, the zoom, the line between two | `core::Look`, all that the window shows of a scene |
| burned in, `output::Burn` | Words that are part of the picture's pixels, such as the frame's number | Words over the view, which are in no file; what a file says of itself |
| sums, `render::Saved` | The light each pixel got so far, not yet divided by its samples: what a picture goes on from | A checksum, `store::Sum` |
| grain, `denoise::Denoiser` | What chance leaves in a picture of few samples, and what takes it out. On screen that is "Denoise" | Noise, a pattern in a material; `Grain` in `render/shaders` |
| calm, `render::Calm` | Takes the grain out of a view while it moves, from what the pictures before it knew. On screen that is "Denoise", too | `Denoiser`, for finished renders |
| `Grainy` in `render/shaders` and `denoise` | What is to be known of a pixel to take its grain out | |
| steady, `denoise::Steady` | A picture of an animation that also goes by those beside it, so it doesn't flicker. `Cleaned` is one pixel without its grain, before that | |
| beside (a frame), `output::beside::Beside` | The two frames before one and the two after, as the list of a render has them | |
| `render::Moved`, `Finder`, `Sight` | How things got from one picture to another; finds where what a pixel shows is there; one of the two pictures, as it needs it | `view::moved`, what materials move |
| simulation | The nodes between the start and end of one, which go on from moment to moment | A job |
| world (of simulations), `nodes::world::World` | The simulations that feel each other and go on one clock | The space objects are in |
| pass, `nodes::Step` | One small move of a world. A frame can take several | A step to undo; a step of a shape |
| run, `nodes::Run` | The frames of one world with these settings, known by their keys | A run in a zone; a script that runs |
| frame (kept), `nodes::runs::Frame` | What one simulation shows at one frame, on the disk | The number on the time bar |
| state (of a run) | All that is needed to go on from a moment, hidden values too | `core::State`, what the window reads |
| wish, `nodes::Wish` | A frame that somebody looks at and that is not there yet | A want, which the engine works out itself |
| bake, `nodes::Bake` | Frames of a simulation that stay whatever changes | |
| shelf, `store::Shelf` | A folder where data stays until a person deletes it | `store::Disk`, the cache |
| worker process, `core::worker::Worker` | The process that simulates | A worker thread of `jobs` |
| step (on an object), `core::Adding::Step` | A node that goes between an object and what it shows | A step of a recipe; a step to undo |
| tag | What stands over a node card: the object that shows it, or that none does yet | |
| preview | A node that the view shows for now, without a change to the scene | |
| result | What a node made. It never changes, and is known by its key | |
| key, `nodes::Key` | Stands for a result: everything it depends on, in one sum | A key on the keyboard; a key of an animation |
| want, `nodes::Want` | A node whose result someone asks for | |
| wrong, `nodes::Wrong` | Why a node has no result: it failed, is not here yet, or waits for another | |
| given, `nodes::Given` | What takes the place of a node when a graph is worked out in part | |
| block, `store::Block` | Data that never changes, known by its sum | |
| pack, `store::PackFile` | A file of blocks, one after the other | A scene packed into one file to send: that is `scene::one_file` |
| data, `scene::data` | The big texts of a scene, in packs beside its file | `nodes::Data`: what a result holds |
| outside file, `scene::outside` | A file that a scene uses and doesn't hold. Its print (`Print`) is what it is known again by: size, date, sum | |
| piece, `Scene::piece` | Some objects of a scene with all they need, as a scene of its own: what is copied, pasted and brought in | |
| older version | A file of the scene from before a save, `shot.orrastra1` | A version is a state in memory |
| budget, share, `store::Budget` | All the memory results and jobs may hold; what one job was given of it | The limit of the graphics card: `store::CardMemory`, shared as `CardShare` |
| held, `Budget::held` | All memory that counts in the budget: blocks, shares and what is beside them | `History::marks`: a scene that is held |
| short, `store::Short` | Why the view shows less detail: the limit, the card, or so that it stays quick | |
| lost, `store::Lost` | A block that was on the disk and is gone or damaged there | A lost card |
| keep, kept | On the disk for the next time | The data beside a scene (`scene::data`), which is never deleted by itself; older versions, which are files |
| record | A result in a few bytes, with sums in place of its blocks | |
| column, `geometry::Column` | One value for each row (point, corner, face), in blocks. What a person calls an attribute | |
| formula, `geometry::Formula` | What a value wire carries: how to get a number for any row | |
| expression, `nodes::Expression` | A sum typed into a setting, that gives its number at any moment | A formula, which has a number for every row |
| says, `ui::Says` | What an expression on a number says it is, and why it can't if it is broken | |
| thing, `nodes::Thing` | What has settings an expression can be on or read: a node or an object | |
| link | An expression that only reads one other setting, `=ch("Ball.radius")` | A wire between nodes |
| linked scene | Another scene file used as one object, the node type `linked_scene` | A link: that is an expression |
| unloaded, `Object::unloaded` | Left out of the views to save memory, with a box in its place. Still in the scene | Hidden; deleted |
| Point Code, `PointCode` | Lines a person types that change attributes; becomes formulas | |
| look, `Formula::look` | A step of a formula that needs the whole geometry it is worked out on, which it gets as `Here` | `core::Look`: camera, workspace, open panels |
| shape, `field::Shape` | A recipe as nodes make it. Never changes; shared by all that are made from it | `view::Body`, which is a shape made ready to draw |
| face, `field::Face` | A side of a shape, with a name that lasts | `geometry`: a row of a mesh. A font's face, in `nodes/shapes/text` |
| material, `scene::Material` | What an object is made of and how it looks, a record of the scene that objects share | The stuff alone; a tag of a shape |
| matter, stuff, `scene::Matter` | A row of our table: steel, oak, with its density and usual look. A material is made of one | |
| tag | What a shape says a part of it is made of, with the node *Physical Material* | |
| measure, `nodes::Measure` | How much space and skin a shape has in the world, by what it is made of; one of those is a `Portion` | `view`'s size of things on screen |
| weight, weigh | Kilograms, worked out from volume and density each time | How much a point follows a bone |
| handle, `field::Handle` | A point, an edge or a face of a shape that a hand can grab, named by the sides that make it | What a window system gives for a window; a handle of a key's curve |
| side | One flat or round wall of one solid. In `field` also taken as if it had no end | |
| `off` | Where the middle of a solid or an outline lies from its own axes, along them. A pulled side moves the middle, never the axes | How far away: that is *far* |
| follow, `nodes::Followed` | To go along with a part of a shape: an anchor, and where that was last | To go along with a whole object: that is its parent |
| footing, `nodes::Footing` | A shape as it is at a moment, to find in it what is followed | `field::Ground`: of that shape only the steps that one part goes by |
| anchor, `nodes::Anchor` | What is written down to say *there* on a shape: a handle and a place on it | Where picked text begins, in `ui` |
| part, `State::parts` | A point, an edge or a face that is picked | `view::Part`, one object as the 3D view draws it; a part of the speed trial |
| net, `field::Net` | All points, edges and faces of a shape, each with its neighbors | A network of computers |
| sight, `field::Sight` | Asks a shape what hides a place of it from an eye | |
| rule, `picks::Rule` | Finds points, edges and faces from those that are picked, such as a loop | A constraint of an object, whose cards are in `window/rules.rs` |
| among, `picks::Among` | The shapes a rule looks at (`Body`), and their parts (`Item`) | The input `among` of commands: objects by name |
| hinge | The line across a face that stays where it is when the face tilts | |
| cage, `field::Cage` | A solid given by points and the flat faces between them. On screen *Free Shape* | The old app's soft one (`field_cage`), and `Deform::Cage`, which bends space |
| fold | The line across a face of a cage that is not flat any more. The face stays one, in flat pieces (`flats`) | |
| crossing | A line where the surface of a cage goes through itself | |
| parting, `field::cage::Parting` | The edge between two faces of a cage that lie in one plane | A seam: that is of recipes |
| belt, `field::Belt` | The faces of four corners that a loop cut goes through, one after the other | The ring of commands round the pointer |
| parted, `field::Parted` | The points and faces of a cage while its faces are cut apart, and which piece came from which face | |
| rim, `field::Rim`, `Rims` | A closed line that a flat face ends at, around it or around a hole in it; all of one face. On screen also what an inset leaves standing | |
| twin, `field::Twin` | A shape with all its seams at 0, beside the shape itself, to find handles on | |
| bevel, `field::Bevel` | What takes the place of one picked edge: a solid that is cut off or filled in. `BevelStop` is a place on the edge with the size there, `BevelEnd` how it ends, `Corner` how three walls meet there | The seam of a step, which rounds where two shapes meet |
| ruler, `core::Ruler` | What a person measures between two places. It stays in the scene (`rulers`) | `nodes::Measure`: numbers of a shape, for formulas |
| fault, `core::Fault` | One thing that Check Shapes found wrong, or the gap between two objects, which is none. A `Report` holds them | An error: something that could not be done |
| tip, `core::Tip` | A place a ruler holds on to: its start, end or corner. A part of a shape by its handle, or a place | |
| reading, `core::Reading` | What a ruler says now: a length, a radius or an angle, and from where to where | |
| bearing, `field::Bearing` | What a handle is without its ends: a place, a line, a plane or the middle line of a round wall | |
| standpoint, `core::Standpoint` | An object as it is now, for a tip to be held against | |
| route | One way from a finished shape down to a solid in it | The way to a file |
| eye, `field::Eye` | Where a person looks from, as the shape sees it | `core::Camera` |
| spot, `field::Spot` | Where a solid or a copy stands in a shape: moved, turned, sized evenly | A place in the world: `scene::Matrix` |
| work, `gpu::Work` | One batch of steps for the card, sent whole | A job |
| turn, `gpu::Turns` | The place of a work in line. `Turns` hands out the next `Work` when the card has room | Turning the view |
| session, `core::Session` | The folder with all that a crash would lose of one open scene | |
| journal | The file in it that every change is added to, a line each | What a script prints |
| change | What one step made different: each setting, object and wire as it was and as it is | |
| touched, `scene::Touched` | The nodes, objects and wires that a change may be in | |
| copy (in a session) | A whole scene at one version, written beside the person's file | Copy and paste; an instance of an object |
| mark, `History::marks` | A name under which a scene is held | |
| stamp, `scene::Stamp` | Size, date and sum of a file, to see that it is another one now | |
| conflict, `core::Conflict` | The file on the disk is not the one that was opened or saved here | |
| thumbnail | A small picture of the 3D view, kept in a session | A picture, which is the whole window |
| copy, `geometry::copies::Copy` | A point that stands for a thing, turned and sized. The old app and Blender say instance; its nodes keep that word on screen | A duplicate of an object |
| thing, `Geometry::things` | What copies are copies of | An object of the scene |
| real | Of copies: as points and faces of their own (Blender's Realize) | |
| lost | What is wired in but was deleted or can't be worked out. Its places stay | A lost card |
| levels, `levels::Levels` | A geometry in many degrees of detail, as a tree of patches | |
| patch, `levels::Patch` | One branch of that tree: a box, a mesh, and how far it is from the real surface | A part of a shape: that is a face |
| sheet, `nurbs::Sheet` | A part of a smooth surface that is one formula and only a little bent | A flat piece of cloth or metal |
| hem | What hangs down from the edge of a patch, so no gap shows to a finer one | A seam: that is of recipes |
| tree, `field::Tree` | Boxes in boxes, to find what is near or along a ray | |
| plain, `render::Plain` | Of a form in the picture engine: triangles, lines, dots, balls or strands as they come, without a recipe | A plain material |
| strand, `render::Strands` | A hair or a tube: a ball that goes along a curve, as wide as the points say. `Strands`: how all of them are drawn | A line, which is as wide on the screen wherever it is; a strand of a rope |
| stretch | Of a strand: a part between two of its points that hardly turns | Stretching a shape (`field_stretch`) |
| wire (in the picture engine), `Kind::is_wire` | A line or a dot, as thick as a pixel or two wherever it is | A wire between nodes |
| performance log, `core::PerformanceLog` | How busy PC and Orrastra were, second by second. `core::Load` is one reading of the PC, `Average` that of a while | `store`'s record of a result; the list of messages |
| kind of work | What a job does, in the program's own words: the part of a `jobs::JobName` that has no names in it. `jobs::Worked` is what the workers did, by kind | `scene::Kind` |
| lost card | One whose driver was reset, or that is gone. Nothing made with it works any more, and a new `Card` takes its place | A mistake in a program for the card |
| panel, `layout::Panel` | A place in a window that shows an editor. Has an id, so what it remembers is its own | |
| editor, `core::Editor` | What a panel shows: 3D view, objects, settings, steps, nodes, Python, add-ons, AI | The panel itself |
| area, `layout::Area` | One panel, or two areas with a border between them. A window's panels are one area | A plain rectangle, which is `ui::Rect` |
| workspace, `layout::Workspace` | Panels of the main window under a name | |
| layout, `layout::Layout` | All workspaces and windows, and where they are | How the numbers of a buffer lie |
| picture | One finished image of the whole window | A frame of an animation |
| frame, `core::NodeFrame` | A titled box around nodes, as in Blender | |
| frame, `ui::Frame` | The list of things to draw for one picture | To frame: to bring into view (`Look::frame`, as Blender's Frame All) |
| view, `core::View` | One 3D view: its camera and what it shows. `Look::views` are those of all panels | `scene::Object`'s setting "view": whether it is seen there |
| turn, tilt, roll | The three angles of a camera: around the vertical, up and down, and about the line of sight | `gpu::Turns` |
| ways, `core::Ways` | Which button does what to a view: as in Blender, Maya, 3ds Max or Houdini | |
| part, `view::Part` | One object as the 3D view draws it | `core::Part`: a part of the speed trial. `Work::part`: a named stretch of card time |

## Who is who

| Name | Is |
| --- | --- |
| `scene::How` | How a scene is saved: what it was opened from, how many older files are kept |
| `scene::User` | Who uses an outside file: an object, a node, or another part of the scene |
| `scene::outside::Looker` | Looks whether files are there, and asks no folder twice |
| `scene::one_file::Along`, `Without` | An outside file that may come along into a packed scene; what did not |
| `core::Home` | The person's own things on this PC: the startup scene, recent files (`Recent`) |
| `core::Broken` | A file that could not be opened, why, and the older versions beside it |
| `core::Copied` | What goes to the clipboard: a piece, and the names in it |
| `scene::Places` | Where many objects stand at a moment, each parent and target worked out once |
| `scene::Moment` | A time, and how objects and nodes are worked out for it |
| `scene::Recipes` | What the settings of a shape's nodes mean, whichever format they are in: its box, for origins |
| `scene::Ids` | Hands out ids that follow from a first one |
| `core::Desk` | The way to the scene's thread from any thread: ask for a change, read the newest state, start jobs and scripts |
| `core::Edit` | The state a command is changing. It replaces the old one when the command succeeds |
| `nodes::Upstream` | The nodes before one, which it has worked out itself as often as it wants |
| `core::Outliner`, `Filter` | The rows of the scene list, worked out by a job; what it shows and how it is sorted |
| `core::Last`, `History`, `Who` | The last thing done, to adjust or repeat; the names of all steps; whether a person or a script did one |
| `core::Python`, `Script`, `Running` | The Python for scripts, with its output; a text to run; one that runs |
| `core::Scripts`, `Page` | The scripts that are open in the editor, kept through a crash; one of them |
| `core::Addons`, `Addon`, `Offer` | What is installed; one of them as its folder says; a package someone is about to install |
| `core::SceneScript`, `Allow` | A script inside a scene; the person's answer to whether it may run |
| `core::Folders` | Where the person's own files are, and what belongs to this computer |
| `core::Steps`, `StepRow`, `Chain` | The nodes below a shape as a list, first to last; one line of it; steps that are done one after the other |
| `core::WhichStep` | Which step of a shape a node is, to find the same one in another shape |
| `core::Folders` | Where Orrastra keeps what belongs to the person and to this PC |
| `core::journal::Journal`, `Moment` | The thread that writes the session; how the scene and its history stand after one step |
| `core::Go` | Where in time a command sends the window: the first or last frame, some frames on, the next key |
| `core::Preferences`, `PreferenceChange`, `Kept` | What the person chose, at one moment; one change of it; which part of the file it is in |
| `core::Found`, `FoundKind`, `Search` | One line that search found; what it is; how well something fits what was typed |
| `core::Opens` | What a command opens over the window |
| `core::Look` | What belongs to the window and not to the scene: views, what commands ask of the panels. Not undone |
| `core::Camera`, `Navigation`, `Puck` | Where a view looks from; how the person wants the mouse, the keys and a 3D mouse to move it; the part for the 3D mouse |
| `core::Alone`, `Through` | Only some objects shown in one view (Blender's local view); looking from an object |
| `window::Hand`, `Walk`, `Reach` | What a hand is doing to the views; going through the scene; what a ray from the mouse found |
| `core::Pulse`, `Clocks`, `Speeds`, `Trial` | Measuring the window: the longest stop, the three clocks, their worst values, the speed trial |
| `core::hall()` | The made-up test scene, the Storage Hall |
| `core::forest()`, `Woods` | The made-up woods of *File > Forest*; which of them |
| `core::WindowMeter` | Where the performance log hears what the window did |
| `jobs::Jobs`, `Job`, `Urgency` | The workers; one piece of long work; how much someone waits for it |
| `store::Store` | Where blocks are kept: in memory, and on disk when there are too many |
| `store::Use`, `CardUse` | How much memory and disk is used now, and how much may be; the same of the graphics card, and how much plainer the view got for it |
| `levels::Maker` | Makes levels, from a geometry or a mesh |
| `geometry::Geometry`, `Rows`, `Cuts` | Points, faces and curves; the columns of one of them; where its rows are cut into blocks |
| `geometry::Bench` | Where data is worked out: the job that does it and the store its blocks go to |
| `geometry::Evaluator` | Runs formulas over a few rows at a time |
| `geometry::Picture`, `Dots` | A picture that a formula reads, and its dots as few bytes as the file had |
| `judge::Picture`, `Map`, `Score`, `Limits` | A picture as light; how different two look, pixel by pixel; that in three numbers; the most that still counts as the same |
| `render::Reference` | A render so long that others are held to it, made of two halves with different grain, and how much those differ |
| `judge::Flicker`, `LightError`, `Stray` | How much a clip changes that its reference does not; how far the light is off; one of the worst pixels |
| `judge::blind` | Pairs of pictures for a person, who isn't told which is which. The key says it, once all are answered |
| `nodes::Engine` | Works out what is wanted. `Results` is how it stands with that, `Outcome` with one node |
| `nodes::NodeCode`, `Call` | How a type of node is worked out; all that its function gets |
| `nodes::Center` | Which middle of a shape: of its volume, its skin or its points |
| `field::Gauge`, `Probe` | A shape made ready for questions, shared; what one thread asks it with. `Owner` is whose surface is the nearest |
| `field::Mesher`, `Meshed`, `Crossing` | Makes a mesh of a shape's surface, piece by piece; the mesh; a cell that the surface goes through |
| `field::Tiles` | Distances near a surface that no formula describes: what a filter made or a brush left |
| `view::laid::Laid`, `Within::Laid` | Smooth surfaces laid out: their distances in tiles, which stand for their steps in a plain view (`paint::Laid` is a stroke) |
| `nodes::Data`, `Facts` | What runs through a wire; box and counts of it |
| `core::ai::Ai`, `Agent`, `Call`, `Level` | What AI programs can do and did; one program; one script it ran; how much it may do |
| `core::ai::Question` | What only the person can allow, waiting on the screen |
| `core::ai::Shot`, `Shown` | A picture an AI asks for; what it gets |
| `core::ai::Changes` | What is different between two versions of a scene |
| `gpu::Screen` | The window's surface: shows finished pictures |
| `gpu::Painter` | The thread that draws, on one card after another. `News` is what it tells the window |
| `gpu::Checker` | Counts the mistakes Vulkan's own checker finds, also when their card is gone |
| `gpu::Compute`, `gpu::Paint` | A program for the card that works something out; one that draws triangles. `Painting` is one image being drawn into |
| `ui::Ui` | The toolkit on the window's thread: takes `Input`, makes a `Frame` |
| `ui::Code` | A text of many lines being written or read, with colors, line numbers and its own undo |
| `ui::Numeric`, `Change`, `What` | What a number may be and how it is shown; what the person did to one, a color included |
| `ui::Entry` | What typing came to: a value, or a change by one |
| `strokes::Laying`, `Surface` | A stroke that is being drawn; what it asks for the place under the hand |
| `sculpt::Clay`, `Sculpting`, `Strokes`, `Below` | What all strokes left on a shape; one stroke while it is laid; the strokes as a node has them; the shape below them, as it lies in the world |
| `core::Brushes`, `Kit` | Which brush the Sculpt or the Paint tool has in the hand, and how each is set; which of the two they are for |
| `ui::Brush` | Draws a `Frame` on the thread that draws |
| `ui::Sheet` | Many quads that stay on the card and are moved as one: the node editor's canvas |
| `ui::Stroke` | A key with what is held beside it |
| `view::Parts`, `Bodies`, `Body`, `Shown`, `Viewer` | Everything to see in a scene; what one node makes; one solid piece of it, shared by all that are alike; what one picture of the view shows; what draws it |
| `render::Subject`, `Form`, `Kind`, `Thing` | What a picture shows, in plain numbers; one shape in a space of its own; what sort of shape, with what that sort needs; a form in its place |
| in `render/shaders`: `Met`, `Touched`, `Spot`, `Surface` | Which thing a ray met and how far; the place there and how it faces; that place as a material is asked about it; the material there, read once |
| `render::Crowd`, `CrowdPlaced`, page | Many things that stay as they are to each other, ready on the card once; one in its place, with what its things are made of. Things lie on the card in pages, each with a tree of its own | A page of preferences or of a script |
| `render::Large`, `Detail`, `Branch` | A geometry too large to be on the card at its finest; whoever gives its levels of detail; one of those: a mesh that stands for all in it (`levels::Patch` in the engine's words) |
| `render::Material`, `Look`, `Principled`, `OpenPbr` | What a thing is made of, as the engine knows it; how it takes light, in Blender's model or in OpenPBR's |
| `render::Lamp`, `LampKind` | Something that only gives light, as the engine knows it; a sun, a point, a spot or an area, as in Blender, or a sky with a picture. Its `shares` say how much of it counts for what scatters, shines and lets light through |
| `geometry::LightPicture` | The light from everywhere as a picture, with how likely each part of it is asked for |
| `render::Front`, `Slide`, `Doors` | What stands in front of a lamp: a picture its light goes through, and four flaps. In the window a slide is a *Pattern*, with its picture, and doors are *Barn Doors* |
| in `render/src/lights`: `Lamps`, `Tree`, `Branch`, `Shine` | All lamps as the card has them; what a path goes down to choose one; one box of it; where the light of what is in a box gets to |
| `render::Slot`, `Relief` | A number of a look that a formula can give; noise as a relief of the surface, whose finest part becomes roughness |
| `render::Mixture`, `Part`, `Lobe` | Surfaces that share the light; one of them, with how much; whether a surface is all of a look or only one way it takes light |
| `render::Object` | What nodes can ask of the object a thing belongs to |
| `nodes::Shader`, `Part`, `Lobe` | What a wire between shader nodes carries, before the picture engine knows of it |
| `render::Surface` | The same as `Surface` in the shaders, on the processor. `Way`: where a path goes on |
| in `render/shaders`: `Light`, `Looks`, `Facets`, `Film`, `Grain` | What comes back from one side, with the chance of that way; what a pixel gives out about a surface; its shine, from small facets; a thin film's colors; what is scattered like chalk |
| in `render/shaders`: `ILamps`, `LoneSun`, `AllLamps` | What a path asks of the lamps; the program for a picture with one sun or no lamp; the one for all others |
| in `render/shaders`: `Asks`, `Sent` | The lamp a path asks, its light divided by the chance of that; the way to a place on one given lamp |
| in `render/shaders`: chance, `ONLY_WAY` | How likely a way was taken, for each unit of angle; a way that nothing else could have found |
| `field::Written`, step, unit | A shape as rows of numbers that the card reads; one row; a thousandth of its size, the length everything in it is counted in |
| cell, list, block | A small cube of a shape's space; the steps that matter in it; 64 cells beside each other, worked out together |
| in `field/shaders`: `Value`, clear, jump | What a shape's value is at a place, with how far around surely nothing is, and how near it changes at once because something bent meets itself |
| march | Following a ray through one shape, value by value |
| `render::trials` | Made-up subjects for tests and for measuring a card |
| `render::Tracer`, `Quality`, `Limits` | One picture in the making, work by work; what differs between a quick look and a final; how the work is cut up, which changes no bit of it |
| `render::Renderer`, `Order`, `Shown`, `Heard` | The engine's thread; a picture that is wanted; one as far as it is; what the thread tells |
| `render::Follows` | How a picture that is wanted stands to those before and after it: alone, one of many while something moves, or the one at rest after them |
| `render::OnCard` | The renderer works on a card as long as this is there |
| `render::Moves`, moment | Where what moves is while the shutter is open, at moments evenly apart; one of these |
| `Moves::whiles`, while | A thing that is there for a part of the time the shutter is open only, as a shape that changes is |
| `view::Carried` | The simulated parts of a scene, whose points go by their speed between two frames |
| `render::Iris`, peaking | The opening of a lens and where it is sharp; marking what is |
| `render::Exposure`, `Rolling`, `view::Shutter` | How light gets in meanwhile, and where the camera is; a sensor read line by line; when it opens and closes, as the scene or its camera says |
| `render::Saved`, `Given` | The sums of a picture in main memory; what a pixel gives out beside its light |
| `color::Look`, `Grade` | As Blender's "Look" in Color Management (`render::Look` is how a material takes light): a change of contrast before the view; all a scene says about its colors |
| `color::Output`, `Colors` | The screen or file the colors are for; a grade worked out for one, as the card reads it |
| `color::Check`, `Zone` | What is shown in place of the colors to judge the light: false color or clipping; one band of false color |
| `gpu::Bright` | What an HDR screen can do: how bright its white is, and how many times that it goes |
| `render::ToScreen`, `Lay` | The step on the card from light to screen; lays a picture into a larger image |
| path, bounce, sample | Light followed from the eye; its way from one surface to the next; one path of a pixel, to its end |
| `core::Rendered` | What a render did on the card in a while, for the performance log |
| `view::Rendering`, `Subjects` | What the engine gets to render a view; those of all views, so that what did not change stays the same one |
| `window::ViewPen`, `RenderPen` | Gives the window's pictures of the 3D views, on the thread that draws; has the engine draw them |
| `render::Plainly`, `Looks`, `Pane`, `Wanted` | A view without light: what it is of; how it looks; what the card holds for it; what a view shows from now on |
| `view::Surfaces` | The meshes of all shapes that the card can't draw as recipes |
| `core::Folders` | Where a person's own files are: what they would take along, and what is of this PC |
| `window::Window` | Everything inside all windows of Orrastra. Opens none itself, so tests use it without a screen |
| `window::Spot`, `Inner` | Where a window is on the desktop; where its inside is, to carry panels from one to another |
| `app::Open` | One window on the desktop |
| `window::Same`, `Named` | Which settings differ among all that is picked; the objects whose name has something in it. Both from jobs |
| `view::Small`, `small()` | A small picture of what one node made, for its card. Made without the graphics card |
| `view::Mesh` | Triangles as the card gets them, and what a ray meets of them. Not kept in the scene: that is `geometry::Geometry` |
| `window::StepList`, `Made` | What one step list remembers, which can also show the layers of paint; the steps and layers of the active object, for all lists, and the step that made what was clicked on |
| `window::Nodes`, `Hit`, `Grab`, `Carry`, `Pull` | The node editor as it stands; what is under the mouse, and what it holds: cards, or the end of a wire |
| `window::Canvases` | What all node editors share, and the scene with its node on show |
| `window::Infos`, `Pictures`, `Drawn` | What the cards tell about results; their small pictures; the canvas as it looks from far away |
| `window::Finder` | The list that opens over the canvas: nodes to add, types to change into, nodes to find |
| `window::Cards` | The graphics cards of this PC and the one that draws, for the page and for reports |
| `window::Pen` | Draws a whole picture: the 3D view with `ViewPen`, then the rest with `Brush`. `ViewPen` draws fewer pixels while the view moves |
| `app::Hands` | Mouse and keys, from winit's events to `ui::Input` |
| `app::Puck` | What a 3D mouse says |
