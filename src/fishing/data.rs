//! Species, places and achievements.

use super::px::{rgb, C};

#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
pub enum Rarity {
    Common,
    Uncommon,
    Rare,
    VeryRare,
    Secret,
}

impl Rarity {
    pub fn label(self) -> &'static str {
        match self {
            Rarity::Common => "Common",
            Rarity::Uncommon => "Uncommon",
            Rarity::Rare => "Rare",
            Rarity::VeryRare => "Very rare",
            Rarity::Secret => "Secret",
        }
    }
    pub fn color(self) -> C {
        match self {
            Rarity::Common => rgb(196, 206, 214),
            Rarity::Uncommon => rgb(120, 214, 120),
            Rarity::Rare => rgb(96, 170, 255),
            Rarity::VeryRare => rgb(212, 130, 255),
            Rarity::Secret => rgb(255, 206, 72),
        }
    }
    pub fn weight(self) -> f32 {
        match self {
            Rarity::Common => 60.0,
            Rarity::Uncommon => 26.0,
            Rarity::Rare => 9.0,
            Rarity::VeryRare => 3.0,
            Rarity::Secret => 1.6,
        }
    }
    pub fn stars(self) -> usize {
        self as usize + 1
    }
}

/// When a species will bite.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum When {
    Any,
    Night,
    Day,
    Rain,
    NightRain,
    /// Only while the game was opened from the no-connection page.
    Offline,
    /// Only after this species has already been caught once (Cache Carp).
    Repeat(&'static str),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Shape {
    Fish,
    Long,
    Round,
    Flat,
    Boot,
    Duck,
    Jelly,
    Frog,
    Sword,
    Angler,
    Puffer,
    Screen,
    Cod404,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pattern {
    Plain,
    Stripes(C),
    Spots(C),
    Band(C),
    Shine,
}

pub struct Species {
    pub id: &'static str,
    pub name: &'static str,
    pub rarity: Rarity,
    pub desc: &'static str,
    pub cm: (f32, f32),
    /// 0 easy .. 1 brutal.
    pub fight: f32,
    /// Preferred cast distance, 0 near .. 1 far.
    pub dist: (f32, f32),
    /// Bit per location (see LOCATIONS).
    pub at: u8,
    pub when: When,
    pub shape: Shape,
    pub body: C,
    pub belly: C,
    pub fin: C,
    pub pattern: Pattern,
    /// What it says when it lands, if it's the talking kind.
    pub quip: &'static str,
}

const LAKE: u8 = 1;
const POND: u8 = 2;
const RIVER: u8 = 4;
const BAY: u8 = 8;
const COVE: u8 = 16;
const ALL: u8 = 31;

macro_rules! sp {
    ($id:expr, $name:expr, $r:ident, $desc:expr, $cm:expr, $fight:expr, $dist:expr, $at:expr, $when:expr, $shape:ident, $body:expr, $belly:expr, $fin:expr, $pat:expr, $quip:expr) => {
        Species { id: $id, name: $name, rarity: Rarity::$r, desc: $desc, cm: $cm, fight: $fight, dist: $dist, at: $at, when: $when, shape: Shape::$shape, body: $body, belly: $belly, fin: $fin, pattern: $pat, quip: $quip }
    };
}

pub static SPECIES: &[Species] = &[
    // Peaceful Lake
    sp!("bluegill", "Bluegill", Common, "A friendly little panfish. Will bite at anything, including your feelings.", (12.0, 24.0), 0.10, (0.0, 0.5), LAKE, When::Any, Fish, rgb(88, 120, 170), rgb(232, 168, 88), rgb(60, 86, 130), Pattern::Band(rgb(40, 60, 100)), ""),
    sp!("perch", "Yellow Perch", Common, "Stripy, punctual, and always slightly surprised to be here.", (15.0, 32.0), 0.18, (0.2, 0.7), LAKE | RIVER, When::Any, Fish, rgb(196, 176, 64), rgb(238, 226, 160), rgb(220, 110, 50), Pattern::Stripes(rgb(92, 96, 40)), ""),
    sp!("sunfish", "Pumpkinseed", Uncommon, "Shines like a sweet wrapper. Believes it is the main character.", (10.0, 22.0), 0.22, (0.0, 0.4), LAKE | POND, When::Day, Round, rgb(232, 140, 60), rgb(250, 212, 96), rgb(90, 150, 160), Pattern::Spots(rgb(80, 190, 200)), ""),
    sp!("bass", "Largemouth Bass", Uncommon, "Mostly mouth. Has eaten a frog, a duckling and once, a small drone.", (30.0, 62.0), 0.42, (0.3, 0.9), LAKE | POND, When::Any, Fish, rgb(96, 130, 64), rgb(220, 226, 180), rgb(70, 96, 50), Pattern::Band(rgb(50, 70, 36)), ""),
    sp!("trout", "Rainbow Trout", Rare, "Every scale a different mood. Prefers cold water and bigger casts.", (30.0, 70.0), 0.55, (0.55, 1.0), LAKE | RIVER, When::Any, Long, rgb(130, 150, 150), rgb(236, 230, 220), rgb(110, 120, 120), Pattern::Band(rgb(228, 104, 150)), ""),
    sp!("goldcarp", "Golden Carp", VeryRare, "Locals say it grants one wish. Locals say a lot of things.", (50.0, 95.0), 0.72, (0.4, 1.0), LAKE, When::Any, Round, rgb(236, 176, 40), rgb(255, 232, 130), rgb(220, 120, 30), Pattern::Shine, ""),
    // Forest Pond
    sp!("minnow", "Minnow", Common, "Small. Fast. Has never once made a good decision.", (4.0, 9.0), 0.06, (0.0, 0.6), POND | RIVER, When::Any, Long, rgb(150, 160, 150), rgb(220, 226, 216), rgb(120, 130, 120), Pattern::Band(rgb(70, 80, 80)), ""),
    sp!("frog", "Not a Fish", Uncommon, "Definitely a frog. Counts anyway. It insisted.", (6.0, 14.0), 0.20, (0.0, 0.35), POND, When::Any, Frog, rgb(92, 168, 72), rgb(214, 226, 130), rgb(60, 120, 50), Pattern::Spots(rgb(50, 100, 40)), "ribbit."),
    sp!("pike", "Northern Pike", Uncommon, "Built like a torpedo with a grudge. Watch the teeth.", (45.0, 110.0), 0.50, (0.4, 1.0), POND | RIVER, When::Any, Long, rgb(84, 112, 70), rgb(220, 220, 170), rgb(120, 90, 50), Pattern::Spots(rgb(214, 214, 150)), ""),
    sp!("koi", "Koi", Rare, "Escaped from a fancy garden and never looked back.", (35.0, 80.0), 0.45, (0.2, 0.7), POND, When::Day, Round, rgb(244, 244, 236), rgb(255, 255, 250), rgb(230, 90, 50), Pattern::Spots(rgb(232, 80, 40)), ""),
    sp!("catfish", "Whiskered Catfish", Uncommon, "Hangs around the bottom thinking about old times.", (30.0, 90.0), 0.48, (0.5, 1.0), POND | RIVER, When::Night, Flat, rgb(96, 84, 70), rgb(190, 180, 160), rgb(70, 60, 50), Pattern::Plain, ""),
    // Misty River
    sp!("grayling", "Grayling", Common, "Has a sail for a back fin and no plans to explain it.", (25.0, 45.0), 0.25, (0.2, 0.8), RIVER, When::Any, Fish, rgb(130, 130, 150), rgb(214, 214, 224), rgb(150, 100, 170), Pattern::Spots(rgb(70, 70, 90)), ""),
    sp!("brooktrout", "Brook Trout", Common, "Speckled like a starry night. Smells faintly of pine.", (18.0, 40.0), 0.28, (0.0, 0.6), RIVER, When::Any, Long, rgb(74, 96, 80), rgb(232, 120, 70), rgb(220, 90, 60), Pattern::Spots(rgb(240, 200, 110)), ""),
    sp!("salmon", "Silver Salmon", Uncommon, "Swims upstream on principle.", (50.0, 90.0), 0.52, (0.5, 1.0), RIVER | BAY, When::Any, Long, rgb(160, 176, 190), rgb(240, 240, 244), rgb(120, 136, 150), Pattern::Shine, ""),
    sp!("ghosteel", "Ghost Eel", Rare, "Translucent, polite, and only out after dark.", (60.0, 140.0), 0.62, (0.3, 0.9), RIVER, When::Night, Long, rgb(180, 210, 220), rgb(220, 240, 244), rgb(150, 190, 210), Pattern::Shine, ""),
    sp!("sturgeon", "Ancient Sturgeon", VeryRare, "Older than the river. Possibly older than the internet.", (120.0, 240.0), 0.85, (0.7, 1.0), RIVER, When::Any, Long, rgb(96, 100, 96), rgb(184, 184, 170), rgb(70, 72, 70), Pattern::Stripes(rgb(150, 150, 140)), ""),
    // Moonlight Bay
    sp!("mackerel", "Mackerel", Common, "Zippy and stripy. Travels with forty of its closest friends.", (25.0, 45.0), 0.30, (0.2, 0.8), BAY, When::Any, Fish, rgb(60, 120, 120), rgb(220, 230, 230), rgb(40, 80, 90), Pattern::Stripes(rgb(20, 50, 60)), ""),
    sp!("moonjelly", "Moon Jelly", Common, "Ninety-five percent water, five percent vibes.", (10.0, 30.0), 0.12, (0.0, 1.0), BAY, When::Night, Jelly, rgb(196, 200, 244), rgb(236, 236, 255), rgb(170, 160, 230), Pattern::Plain, ""),
    sp!("lantern", "Lanternfish", Uncommon, "Brings its own light. Very considerate.", (5.0, 15.0), 0.30, (0.5, 1.0), BAY, When::Night, Fish, rgb(40, 60, 100), rgb(110, 140, 200), rgb(30, 40, 80), Pattern::Spots(rgb(120, 240, 255)), ""),
    sp!("moonfish", "Silver Moonfish", Rare, "Round as the moon and twice as smug about it.", (40.0, 120.0), 0.58, (0.4, 1.0), BAY, When::Any, Round, rgb(200, 210, 226), rgb(244, 246, 252), rgb(220, 110, 100), Pattern::Shine, ""),
    sp!("angler", "Deep Anglerfish", VeryRare, "Its lure is a tiny lamp. Its manners are not.", (40.0, 100.0), 0.80, (0.75, 1.0), BAY, When::Night, Angler, rgb(70, 50, 60), rgb(110, 80, 90), rgb(50, 36, 44), Pattern::Plain, ""),
    // Hidden Cove
    sp!("clown", "Clownfish", Common, "Lives in a stinging anemone and calls it cosy.", (6.0, 12.0), 0.16, (0.0, 0.5), COVE, When::Any, Round, rgb(248, 128, 40), rgb(250, 160, 80), rgb(30, 30, 30), Pattern::Stripes(rgb(250, 250, 250)), ""),
    sp!("puffer", "Pufferfish", Uncommon, "Do not startle. Do not lick. Do not ask why we wrote that.", (12.0, 35.0), 0.36, (0.0, 0.6), COVE, When::Any, Puffer, rgb(214, 190, 120), rgb(246, 236, 200), rgb(170, 140, 80), Pattern::Spots(rgb(120, 90, 50)), ""),
    sp!("parrot", "Parrotfish", Uncommon, "Chews coral, makes sand. You have walked on its lunch.", (30.0, 70.0), 0.40, (0.2, 0.8), COVE, When::Day, Fish, rgb(70, 190, 170), rgb(150, 230, 200), rgb(230, 110, 180), Pattern::Band(rgb(240, 120, 190)), ""),
    sp!("swordfish", "Swordfish", VeryRare, "Fights like a fencing champion. Far casts only.", (150.0, 300.0), 0.90, (0.8, 1.0), COVE | BAY, When::Any, Sword, rgb(70, 90, 140), rgb(200, 210, 226), rgb(50, 66, 110), Pattern::Plain, ""),
    sp!("coelacanth", "Coelacanth", VeryRare, "Was meant to have gone extinct ages ago. Didn't read the memo.", (100.0, 200.0), 0.82, (0.6, 1.0), COVE, When::Night, Fish, rgb(50, 70, 110), rgb(110, 130, 170), rgb(40, 56, 90), Pattern::Spots(rgb(220, 220, 230)), ""),
    // Odd things that turn up anywhere
    sp!("boot", "Old Boot", Uncommon, "Size 11. Left foot. The search for the right one continues.", (26.0, 32.0), 0.05, (0.0, 1.0), ALL, When::Any, Boot, rgb(110, 76, 50), rgb(150, 110, 76), rgb(70, 50, 36), Pattern::Plain, ""),
    sp!("duck", "Rubber Duck", Rare, "Debugged a thousand programs. Now enjoying retirement.", (8.0, 12.0), 0.05, (0.0, 0.5), LAKE | POND | COVE, When::Any, Duck, rgb(250, 214, 50), rgb(255, 236, 120), rgb(240, 130, 40), Pattern::Plain, "squeak."),
    // Secrets
    sp!("cod404", "404 Cod Not Found", Secret, "You reeled in... nothing? The line is heavy with something that isn't there.", (40.4, 40.4), 0.60, (0.85, 1.0), ALL, When::Any, Cod404, rgb(253, 214, 10), rgb(255, 236, 120), rgb(24, 20, 10), Pattern::Plain, "the cod you requested could not be found."),
    sp!("bsod", "The Blue Screenfish", Secret, "A fatal exception has occurred in the lake. Press any key to keep fishing.", (30.0, 60.0), 0.70, (0.3, 1.0), BAY | RIVER | LAKE, When::NightRain, Screen, rgb(16, 72, 200), rgb(40, 100, 230), rgb(250, 250, 255), Pattern::Plain, ":( your fish ran into a problem."),
    sp!("cachecarp", "Cache Carp", Secret, "Loaded instantly. You're fairly sure you've caught this exact fish before.", (45.0, 80.0), 0.40, (0.0, 1.0), LAKE, When::Repeat("goldcarp"), Round, rgb(120, 200, 240), rgb(200, 236, 255), rgb(70, 140, 200), Pattern::Shine, "served from cache in 0 ms."),
    sp!("offline", "The Legendary Offline Salmon", Secret, "Only bites when the internet's gone. Glows faintly with unsent messages.", (90.0, 130.0), 0.78, (0.4, 1.0), ALL, When::Offline, Long, rgb(250, 190, 120), rgb(255, 236, 200), rgb(240, 140, 80), Pattern::Shine, "no signal. no problem."),
];

pub fn species(id: &str) -> Option<&'static Species> {
    SPECIES.iter().find(|s| s.id == id)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Scene {
    Lake,
    Pond,
    River,
    Bay,
    Cove,
}

pub struct Location {
    pub name: &'static str,
    pub blurb: &'static str,
    pub scene: Scene,
    /// Species discovered before this place opens.
    pub needs: usize,
    pub water: C,
    pub deep: C,
    pub horizon: f32,
}

pub static LOCATIONS: [Location; 5] = [
    Location { name: "Peaceful Lake", blurb: "Mountains, pines, and the quietest water around.", scene: Scene::Lake, needs: 0, water: rgb(52, 120, 196), deep: rgb(18, 50, 110), horizon: 0.44 },
    Location { name: "Forest Pond", blurb: "Lily pads, reeds and fireflies once the sun goes down.", scene: Scene::Pond, needs: 4, water: rgb(46, 112, 120), deep: rgb(16, 52, 60), horizon: 0.50 },
    Location { name: "Misty River", blurb: "Cold, quick water. The mist never quite lifts.", scene: Scene::River, needs: 9, water: rgb(70, 118, 150), deep: rgb(28, 58, 86), horizon: 0.46 },
    Location { name: "Moonlight Bay", blurb: "Always a little after sunset. Strange things rise at night.", scene: Scene::Bay, needs: 14, water: rgb(30, 64, 130), deep: rgb(8, 20, 54), horizon: 0.48 },
    Location { name: "Hidden Cove", blurb: "Warm, clear water behind the cliffs. Bring sunscreen.", scene: Scene::Cove, needs: 19, water: rgb(40, 176, 196), deep: rgb(14, 90, 140), horizon: 0.47 },
];

pub struct Achievement {
    pub id: &'static str,
    pub name: &'static str,
    pub how: &'static str,
    pub secret: bool,
}

pub static ACHIEVEMENTS: &[Achievement] = &[
    Achievement { id: "first", name: "First Bite", how: "Catch your first fish.", secret: false },
    Achievement { id: "ten", name: "Getting Hooked", how: "Catch 10 fish.", secret: false },
    Achievement { id: "fifty", name: "Old Salt", how: "Catch 50 fish.", secret: false },
    Achievement { id: "species10", name: "Field Guide", how: "Discover 10 species.", secret: false },
    Achievement { id: "allplaces", name: "Explorer", how: "Unlock every fishing spot.", secret: false },
    Achievement { id: "perfect", name: "Smooth Operator", how: "Land a fish without it ever leaving the zone.", secret: false },
    Achievement { id: "night", name: "Night Owl", how: "Catch something after dark.", secret: false },
    Achievement { id: "rain", name: "Singing in the Rain", how: "Catch something in the rain.", secret: false },
    Achievement { id: "giant", name: "The One That Didn't Get Away", how: "Catch a fish over 150 cm.", secret: false },
    Achievement { id: "secret", name: "Glitch in the Water", how: "Catch a secret fish.", secret: true },
    Achievement { id: "offline", name: "Off the Grid", how: "Catch the Legendary Offline Salmon.", secret: true },
    Achievement { id: "boots2", name: "A Matching Pair?", how: "Fish up two old boots.", secret: true },
    Achievement { id: "duckfriend", name: "Rubber Duck Debugging", how: "Rescue the rubber duck.", secret: true },
];
