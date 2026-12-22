use egui::{Color32, ColorImage, TextureHandle, TextureOptions};
use std::collections::HashMap;

pub const BUILTIN_ICON_KEYS: &[(&str, &str)] = &[
    ("grass", "Grass Block"),
    ("diamond", "Diamond"),
    ("sword", "Diamond Sword"),
    ("pickaxe", "Pickaxe"),
    ("creeper", "Creeper"),
    ("redstone", "Redstone"),
    ("ender", "Ender Pearl"),
    ("command", "Command Block"),
    ("tnt", "TNT"),
    ("chest", "Chest"),
    ("potion", "Potion"),
    ("book", "Enchanted Book"),
    ("fabric", "Fabric"),
    ("forge", "Forge"),
    ("neoforge", "NeoForge"),
    ("quilt", "Quilt"),
];

pub struct SigmaIcons {
    pub logo: TextureHandle,
    pub add_plus: TextureHandle,
    pub folder: TextureHandle,
    pub settings: TextureHandle,
    pub help: TextureHandle,
    pub news: TextureHandle,
    pub console: TextureHandle,
    pub prism_cat: TextureHandle,
    pub player_head: TextureHandle,
    pub modrinth: TextureHandle,
    pub curseforge: TextureHandle,
    pub ftb: TextureHandle,
    pub technic: TextureHandle,
    pub microsoft: TextureHandle,
    pub offline: TextureHandle,
    pub instance_icons: HashMap<String, TextureHandle>,
}

impl SigmaIcons {
    pub fn load(ctx: &egui::Context) -> Self {
        let opts = TextureOptions::NEAREST;
        let mut instance_icons = HashMap::new();
        for (k, _) in BUILTIN_ICON_KEYS {
            instance_icons.insert(
                (*k).to_string(),
                ctx.load_texture(format!("inst_ico_{}", k), make_instance_icon(k), opts),
            );
        }

        Self {
            logo: ctx.load_texture("prism_logo", make_prism_logo(), opts),
            add_plus: ctx.load_texture("add_plus_ico", make_add_plus_icon(), opts),
            folder: ctx.load_texture("folder_ico", make_folder_icon(), opts),
            settings: ctx.load_texture("settings_ico", make_settings_icon(), opts),
            help: ctx.load_texture("help_ico", make_help_icon(), opts),
            news: ctx.load_texture("news_ico", make_news_icon(), opts),
            console: ctx.load_texture("console_ico", make_console_icon(), opts),
            prism_cat: ctx.load_texture("prism_cat_ico", make_prism_cat(), opts),
            player_head: ctx.load_texture("player_head_ico", make_player_head(), opts),
            modrinth: ctx.load_texture("modrinth_ico", make_modrinth_icon(), opts),
            curseforge: ctx.load_texture("curseforge_ico", make_curseforge_icon(), opts),
            ftb: ctx.load_texture("ftb_ico", make_ftb_icon(), opts),
            technic: ctx.load_texture("technic_ico", make_technic_icon(), opts),
            microsoft: ctx.load_texture("ms_ico", make_microsoft_logo(), opts),
            offline: ctx.load_texture("offline_ico", make_offline_logo(), opts),
            instance_icons,
        }
    }

    pub fn get_instance_icon(&self, key: &str) -> &TextureHandle {
        self.instance_icons
            .get(key)
            .or_else(|| self.instance_icons.get("grass"))
            .unwrap_or(&self.logo)
    }
}

struct Canvas {
    w: usize,
    h: usize,
    pixels: Vec<Color32>,
}

impl Canvas {
    fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            pixels: vec![Color32::TRANSPARENT; w * h],
        }
    }

    fn set(&mut self, x: i32, y: i32, c: Color32) {
        if x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h {
            self.pixels[y as usize * self.w + x as usize] = c;
        }
    }

    fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: Color32) {
        for py in y..(y + h) {
            for px in x..(x + w) {
                self.set(px, py, c);
            }
        }
    }

    fn into_image(self) -> ColorImage {
        ColorImage {
            size: [self.w, self.h],
            pixels: self.pixels,
        }
    }
}

/// PrismLauncher-inspired Triangular Prism refracting rainbow beams!
pub fn make_prism_logo() -> ColorImage {
    let mut c = Canvas::new(24, 24);
    let bg_dark = Color32::from_rgb(20, 24, 34);
    let border = Color32::from_rgb(220, 232, 250);
    let white = Color32::WHITE;

    // Incoming white light beam on left
    for x in 1..9 {
        c.fill_rect(x, 12 - (x / 4), 1, 2, white);
    }

    // Outgoing rainbow spectrum beams on right
    let spectrum = [
        Color32::from_rgb(244, 78, 99),
        Color32::from_rgb(255, 168, 52),
        Color32::from_rgb(250, 226, 72),
        Color32::from_rgb(66, 218, 122),
        Color32::from_rgb(56, 198, 255),
        Color32::from_rgb(168, 114, 255),
    ];
    for (i, col) in spectrum.iter().enumerate() {
        for dx in 0..8 {
            let x = 15 + dx;
            let y = 8 + i as i32 + (dx / 3);
            c.set(x, y, *col);
            c.set(x, y + 1, *col);
        }
    }

    // Central Equilateral Prism Triangle
    for row in 0..16 {
        let y = 4 + row;
        let half = (row + 1) / 2;
        for x in (12 - half)..=(12 + half) {
            let is_edge = x == 12 - half || x == 12 + half || row == 15;
            c.set(x, y, if is_edge { border } else { bg_dark });
        }
    }
    c.into_image()
}

fn make_instance_icon(key: &str) -> ColorImage {
    match key {
        "grass" => make_grass_block(),
        "diamond" => {
            let mut c = Canvas::new(24, 24);
            let d1 = Color32::from_rgb(32, 168, 196);
            let d2 = Color32::from_rgb(84, 236, 250);
            let hi = Color32::from_rgb(206, 254, 255);
            c.fill_rect(7, 4, 10, 16, d1);
            c.fill_rect(5, 7, 14, 11, d1);
            c.fill_rect(7, 6, 10, 12, d2);
            c.fill_rect(8, 7, 4, 4, hi);
            c.into_image()
        }
        "sword" => {
            let mut c = Canvas::new(24, 24);
            let blade = Color32::from_rgb(76, 232, 248);
            let edge = Color32::from_rgb(26, 142, 168);
            let hilt = Color32::from_rgb(138, 92, 48);
            let gold = Color32::from_rgb(246, 202, 68);
            for i in 0..12 {
                c.fill_rect(9 + i, 12 - i, 3, 3, edge);
                c.fill_rect(10 + i, 12 - i, 2, 2, blade);
            }
            c.fill_rect(6, 12, 6, 2, gold);
            c.fill_rect(8, 12, 2, 6, gold);
            c.fill_rect(4, 17, 4, 3, hilt);
            c.into_image()
        }
        "pickaxe" => {
            let mut c = Canvas::new(24, 24);
            let head = Color32::from_rgb(76, 232, 248);
            let stick = Color32::from_rgb(142, 96, 52);
            for i in 0..13 {
                c.fill_rect(4 + i, 18 - i, 2, 2, stick);
            }
            c.fill_rect(9, 3, 9, 3, head);
            c.fill_rect(17, 5, 3, 8, head);
            c.into_image()
        }
        "creeper" => {
            let mut c = Canvas::new(24, 24);
            let g1 = Color32::from_rgb(68, 186, 62);
            let g2 = Color32::from_rgb(92, 212, 82);
            let blk = Color32::from_rgb(18, 24, 18);
            c.fill_rect(3, 3, 18, 18, g1);
            c.fill_rect(5, 4, 6, 5, g2);
            c.fill_rect(14, 13, 5, 6, g2);
            // Face
            c.fill_rect(6, 7, 4, 4, blk);
            c.fill_rect(14, 7, 4, 4, blk);
            c.fill_rect(10, 11, 4, 6, blk);
            c.fill_rect(8, 13, 2, 6, blk);
            c.fill_rect(14, 13, 2, 6, blk);
            c.into_image()
        }
        "redstone" => {
            let mut c = Canvas::new(24, 24);
            let r1 = Color32::from_rgb(168, 18, 28);
            let r2 = Color32::from_rgb(242, 38, 52);
            let hi = Color32::from_rgb(255, 132, 138);
            c.fill_rect(6, 7, 12, 12, r1);
            c.fill_rect(8, 5, 8, 14, r2);
            c.fill_rect(10, 8, 4, 4, hi);
            c.into_image()
        }
        "ender" => {
            let mut c = Canvas::new(24, 24);
            let outer = Color32::from_rgb(16, 78, 72);
            let mid = Color32::from_rgb(34, 152, 134);
            let pupil = Color32::from_rgb(154, 246, 186);
            c.fill_rect(5, 5, 14, 14, outer);
            c.fill_rect(7, 7, 10, 10, mid);
            c.fill_rect(11, 8, 2, 8, pupil);
            c.into_image()
        }
        "command" => {
            let mut c = Canvas::new(24, 24);
            let body = Color32::from_rgb(198, 132, 92);
            let dark = Color32::from_rgb(132, 82, 54);
            let cyan = Color32::from_rgb(84, 226, 212);
            c.fill_rect(3, 3, 18, 18, dark);
            c.fill_rect(4, 4, 16, 16, body);
            c.fill_rect(9, 9, 6, 6, dark);
            c.fill_rect(10, 10, 4, 4, cyan);
            c.into_image()
        }
        "tnt" => {
            let mut c = Canvas::new(24, 24);
            let red = Color32::from_rgb(218, 46, 38);
            let w = Color32::WHITE;
            let blk = Color32::from_rgb(24, 24, 24);
            c.fill_rect(3, 3, 18, 18, red);
            c.fill_rect(3, 9, 18, 6, w);
            c.fill_rect(6, 10, 3, 4, blk);
            c.fill_rect(11, 10, 3, 4, blk);
            c.fill_rect(16, 10, 3, 4, blk);
            c.into_image()
        }
        "chest" => {
            let mut c = Canvas::new(24, 24);
            let wood = Color32::from_rgb(184, 120, 46);
            let dark = Color32::from_rgb(76, 46, 16);
            let gold = Color32::from_rgb(250, 214, 72);
            c.fill_rect(3, 4, 18, 16, dark);
            c.fill_rect(4, 5, 16, 14, wood);
            c.fill_rect(3, 10, 18, 2, dark);
            c.fill_rect(10, 9, 4, 5, gold);
            c.into_image()
        }
        "potion" => {
            let mut c = Canvas::new(24, 24);
            let glass = Color32::from_rgb(176, 224, 250);
            let liq = Color32::from_rgb(212, 68, 238);
            let cork = Color32::from_rgb(168, 116, 66);
            c.fill_rect(10, 3, 4, 3, cork);
            c.fill_rect(9, 6, 6, 4, glass);
            c.fill_rect(6, 10, 12, 10, glass);
            c.fill_rect(7, 12, 10, 7, liq);
            c.into_image()
        }
        "book" => {
            let mut c = Canvas::new(24, 24);
            let cov = Color32::from_rgb(132, 64, 168);
            let page = Color32::from_rgb(245, 238, 218);
            let gold = Color32::from_rgb(250, 212, 72);
            c.fill_rect(5, 4, 14, 16, cov);
            c.fill_rect(16, 5, 3, 14, page);
            c.fill_rect(5, 10, 11, 3, gold);
            c.into_image()
        }
        "fabric" => {
            let mut c = Canvas::new(24, 24);
            let cream = Color32::from_rgb(219, 210, 184);
            let rim = Color32::from_rgb(156, 142, 114);
            c.fill_rect(3, 3, 18, 18, rim);
            c.fill_rect(5, 5, 14, 14, cream);
            c.fill_rect(8, 7, 8, 2, rim);
            c.fill_rect(8, 7, 2, 10, rim);
            c.fill_rect(8, 11, 6, 2, rim);
            c.into_image()
        }
        "forge" => {
            let mut c = Canvas::new(24, 24);
            let navy = Color32::from_rgb(32, 46, 78);
            let steel = Color32::from_rgb(214, 172, 108);
            c.fill_rect(3, 3, 18, 18, navy);
            c.fill_rect(5, 8, 14, 4, steel);
            c.fill_rect(9, 12, 6, 4, steel);
            c.fill_rect(6, 16, 12, 3, steel);
            c.into_image()
        }
        "neoforge" => {
            let mut c = Canvas::new(24, 24);
            let org = Color32::from_rgb(236, 118, 42);
            let w = Color32::WHITE;
            let dark = Color32::from_rgb(42, 28, 22);
            c.fill_rect(5, 4, 4, 5, org);
            c.fill_rect(15, 4, 4, 5, org);
            c.fill_rect(4, 8, 16, 11, org);
            c.fill_rect(7, 14, 10, 5, w);
            c.fill_rect(7, 11, 2, 2, dark);
            c.fill_rect(15, 11, 2, 2, dark);
            c.fill_rect(11, 15, 2, 2, dark);
            c.into_image()
        }
        "quilt" => {
            let mut c = Canvas::new(24, 24);
            c.fill_rect(4, 4, 8, 8, Color32::from_rgb(156, 78, 232));
            c.fill_rect(12, 4, 8, 8, Color32::from_rgb(232, 78, 168));
            c.fill_rect(4, 12, 8, 8, Color32::from_rgb(78, 164, 242));
            c.fill_rect(12, 12, 8, 8, Color32::from_rgb(112, 92, 242));
            c.into_image()
        }
        _ => make_grass_block(),
    }
}

fn make_grass_block() -> ColorImage {
    let mut c = Canvas::new(32, 32);
    let grass_top = Color32::from_rgb(102, 198, 72);
    let grass_top2 = Color32::from_rgb(86, 178, 58);
    let grass_side_l = Color32::from_rgb(76, 158, 52);
    let grass_side_r = Color32::from_rgb(58, 128, 40);
    let dirt_l = Color32::from_rgb(138, 94, 58);
    let dirt_l2 = Color32::from_rgb(118, 78, 46);
    let dirt_r = Color32::from_rgb(104, 68, 40);
    let dirt_r2 = Color32::from_rgb(88, 56, 32);

    for y in 2i32..16 {
        let dy = (y - 9).abs();
        let half_w = 13 - dy * 2;
        if half_w > 0 {
            for x in (16 - half_w)..(16 + half_w) {
                let col = if (x + y) % 3 == 0 { grass_top2 } else { grass_top };
                c.set(x, y, col);
            }
        }
    }

    for row in 0..15 {
        for dx in 0..13 {
            let lx = 3 + dx;
            let ly = 9 + (dx / 2) + row;
            let is_grass = row < 4 + ((dx * 3) % 3);
            let lcol = if is_grass {
                grass_side_l
            } else if (lx + ly) % 4 == 0 {
                dirt_l2
            } else {
                dirt_l
            };
            c.set(lx, ly, lcol);

            let rx = 28 - dx;
            let ry = 9 + (dx / 2) + row;
            let rcol = if is_grass {
                grass_side_r
            } else if (rx + ry) % 4 == 0 {
                dirt_r2
            } else {
                dirt_r
            };
            c.set(rx, ry, rcol);
        }
    }
    c.into_image()
}

fn make_player_head() -> ColorImage {
    let mut c = Canvas::new(16, 16);
    let skin = Color32::from_rgb(198, 146, 114);
    let skin2 = Color32::from_rgb(176, 124, 94);
    let hair = Color32::from_rgb(66, 44, 28);
    let eye_w = Color32::WHITE;
    let eye_b = Color32::from_rgb(66, 56, 138);
    let beard = Color32::from_rgb(108, 66, 44);
    c.fill_rect(0, 0, 16, 16, skin);
    c.fill_rect(0, 14, 16, 2, skin2);
    c.fill_rect(0, 0, 16, 4, hair);
    c.fill_rect(0, 4, 2, 2, hair);
    c.fill_rect(14, 4, 2, 2, hair);
    c.fill_rect(2, 8, 2, 2, eye_w);
    c.fill_rect(4, 8, 2, 2, eye_b);
    c.fill_rect(10, 8, 2, 2, eye_b);
    c.fill_rect(12, 8, 2, 2, eye_w);
    c.fill_rect(4, 12, 8, 3, beard);
    c.fill_rect(6, 12, 4, 2, skin);
    c.into_image()
}

fn make_modrinth_icon() -> ColorImage {
    let mut c = Canvas::new(16, 16);
    let g1 = Color32::from_rgb(27, 217, 106);
    let g2 = Color32::from_rgb(18, 152, 74);
    let w = Color32::WHITE;
    c.fill_rect(1, 1, 14, 14, g2);
    c.fill_rect(2, 2, 12, 12, g1);
    c.fill_rect(4, 4, 2, 8, w);
    c.fill_rect(10, 4, 2, 8, w);
    c.fill_rect(6, 5, 4, 3, w);
    c.into_image()
}

fn make_curseforge_icon() -> ColorImage {
    let mut c = Canvas::new(16, 16);
    let bg = Color32::from_rgb(36, 24, 20);
    let org = Color32::from_rgb(241, 100, 54);
    let hi = Color32::from_rgb(255, 168, 76);
    c.fill_rect(1, 1, 14, 14, bg);
    // Anvil + flame silhouette
    c.fill_rect(2, 6, 12, 3, org);
    c.fill_rect(5, 9, 6, 3, org);
    c.fill_rect(4, 12, 8, 2, org);
    c.fill_rect(6, 3, 5, 3, hi);
    c.into_image()
}

fn make_ftb_icon() -> ColorImage {
    let mut c = Canvas::new(16, 16);
    let bg = Color32::from_rgb(26, 38, 56);
    let cy = Color32::from_rgb(56, 198, 244);
    let rd = Color32::from_rgb(238, 86, 66);
    c.fill_rect(1, 1, 14, 14, bg);
    c.fill_rect(3, 4, 4, 8, cy);
    c.fill_rect(3, 4, 6, 2, cy);
    c.fill_rect(3, 7, 5, 2, cy);
    c.fill_rect(10, 4, 3, 8, rd);
    c.into_image()
}

fn make_technic_icon() -> ColorImage {
    let mut c = Canvas::new(16, 16);
    let bl = Color32::from_rgb(42, 144, 228);
    let w = Color32::WHITE;
    c.fill_rect(1, 1, 14, 14, bl);
    c.fill_rect(4, 4, 8, 2, w);
    c.fill_rect(7, 6, 2, 7, w);
    c.into_image()
}

fn make_microsoft_logo() -> ColorImage {
    let mut c = Canvas::new(16, 16);
    c.fill_rect(1, 1, 6, 6, Color32::from_rgb(242, 80, 34));
    c.fill_rect(9, 1, 6, 6, Color32::from_rgb(127, 186, 0));
    c.fill_rect(1, 9, 6, 6, Color32::from_rgb(0, 164, 239));
    c.fill_rect(9, 9, 6, 6, Color32::from_rgb(255, 185, 0));
    c.into_image()
}

fn make_offline_logo() -> ColorImage {
    let mut c = Canvas::new(16, 16);
    let g = Color32::from_rgb(156, 174, 204);
    let bg = Color32::from_rgb(32, 38, 52);
    c.fill_rect(1, 1, 14, 14, bg);
    c.fill_rect(6, 3, 4, 4, g);
    c.fill_rect(4, 9, 8, 4, g);
    c.into_image()
}

fn make_settings_icon() -> ColorImage {
    let mut c = Canvas::new(16, 16);
    let g = Color32::from_rgb(214, 222, 238);
    c.fill_rect(6, 1, 4, 14, g);
    c.fill_rect(1, 6, 14, 4, g);
    c.fill_rect(3, 3, 10, 10, g);
    c.fill_rect(6, 6, 4, 4, Color32::TRANSPARENT);
    c.into_image()
}

fn make_help_icon() -> ColorImage {
    let mut c = Canvas::new(16, 16);
    let bl = Color32::from_rgb(84, 168, 248);
    let w = Color32::WHITE;
    c.fill_rect(2, 2, 12, 12, bl);
    c.fill_rect(6, 4, 4, 2, w);
    c.fill_rect(9, 6, 2, 2, w);
    c.fill_rect(7, 8, 2, 2, w);
    c.fill_rect(7, 11, 2, 2, w);
    c.into_image()
}

fn make_news_icon() -> ColorImage {
    let mut c = Canvas::new(16, 16);
    let paper = Color32::from_rgb(228, 234, 246);
    let line = Color32::from_rgb(64, 78, 108);
    c.fill_rect(2, 2, 12, 12, paper);
    c.fill_rect(4, 4, 8, 2, line);
    c.fill_rect(4, 8, 8, 1, line);
    c.fill_rect(4, 10, 6, 1, line);
    c.into_image()
}

fn make_console_icon() -> ColorImage {
    let mut c = Canvas::new(16, 16);
    let bg = Color32::from_rgb(24, 34, 46);
    let fg = Color32::from_rgb(74, 214, 128);
    c.fill_rect(1, 2, 14, 12, bg);
    c.fill_rect(3, 5, 2, 2, fg);
    c.fill_rect(5, 7, 2, 2, fg);
    c.fill_rect(3, 9, 2, 2, fg);
    c.fill_rect(8, 10, 5, 2, fg);
    c.into_image()
}

fn make_prism_cat() -> ColorImage {
    let mut c = Canvas::new(32, 28);
    let fur = Color32::from_rgb(236, 198, 152);
    let fur_d = Color32::from_rgb(198, 154, 108);
    let ear_in = Color32::from_rgb(245, 146, 168);
    let dark = Color32::from_rgb(30, 26, 36);
    let white = Color32::WHITE;
    let nose = Color32::from_rgb(242, 118, 142);
    c.fill_rect(5, 3, 5, 6, fur);
    c.fill_rect(6, 5, 3, 3, ear_in);
    c.fill_rect(22, 3, 5, 6, fur);
    c.fill_rect(23, 5, 3, 3, ear_in);
    c.fill_rect(5, 8, 22, 16, fur);
    c.fill_rect(4, 11, 24, 13, fur);
    c.fill_rect(11, 8, 2, 4, fur_d);
    c.fill_rect(15, 8, 2, 5, fur_d);
    c.fill_rect(19, 8, 2, 4, fur_d);
    c.fill_rect(9, 13, 3, 3, dark);
    c.set(10, 13, white);
    c.fill_rect(20, 13, 3, 3, dark);
    c.set(21, 13, white);
    c.fill_rect(15, 17, 2, 2, nose);
    c.fill_rect(6, 23, 6, 4, white);
    c.fill_rect(20, 23, 6, 4, white);
    c.into_image()
}

fn make_folder_icon() -> ColorImage {
    let mut c = Canvas::new(16, 16);
    let y1 = Color32::from_rgb(242, 196, 76);
    let y2 = Color32::from_rgb(212, 160, 44);
    c.fill_rect(1, 3, 6, 3, y2);
    c.fill_rect(1, 5, 14, 9, y1);
    c.fill_rect(1, 12, 14, 2, y2);
    c.into_image()
}

fn make_add_plus_icon() -> ColorImage {
    let mut c = Canvas::new(16, 16);
    let g = Color32::from_rgb(74, 214, 128);
    let g2 = Color32::from_rgb(38, 164, 86);
    c.fill_rect(6, 2, 4, 12, g);
    c.fill_rect(2, 6, 12, 4, g);
    c.fill_rect(6, 13, 4, 1, g2);
    c.fill_rect(13, 6, 1, 4, g2);
    c.into_image()
}
