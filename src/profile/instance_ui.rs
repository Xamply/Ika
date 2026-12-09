use super::{load_image, storage, windows_ui};
use crate::minecraft::{
    Instance,
    instance_catalog::{self, JAVA_VENDORS, JavaBuild, LoaderVersion},
    instances::{self, Draft, FALLBACK_VERSIONS, LOADERS},
    modpack_catalog::{self, Catalog, PAGE_SIZE},
    modpacks::{self, DescriptionBlock, Details, Project, Provider},
};
use egui::{
    Align2, Color32 as C, FontFamily, FontId, Painter, Pos2, Rect, Response, Sense, Stroke,
    StrokeKind, TextureHandle, Ui, pos2, vec2,
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, Instant},
};
use winit::{event_loop::EventLoopProxy, window::Window};

#[path = "instance_art.rs"]
pub(super) mod instance_art;
#[path = "instance_gallery.rs"]
mod instance_gallery;
use instance_art::Kind as ArtKind;
use instance_gallery::Gallery;

const BG: C = C::from_rgb(4, 4, 22);
const CARD: C = C::from_rgb(12, 12, 31);
const FIELD: C = C::from_rgb(15, 13, 34);
const LINE: C = C::from_rgb(54, 37, 92);
const WHITE: C = C::from_rgb(241, 245, 249);
const MUTED: C = C::from_rgb(156, 174, 200);
const DIM: C = C::from_rgb(109, 127, 154);
const VIOLET: C = C::from_rgb(143, 94, 255);
const LAVENDER: C = C::from_rgb(196, 181, 253);
const CYAN: C = C::from_rgb(6, 243, 232);
const AMBER: C = C::from_rgb(251, 191, 36);
const NONE: C = C::TRANSPARENT;
const UV: Rect = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));
const CREATE_COVER: &str = "shader_bsl_shaders_42";

const RANDOM_INSTANCE_NAMES: &[&str] = &[
    "Mondongo",
    "Pepesaurio",
    "Andlea",
    "Pepe",
    "Chocolate",
    "Poppy",
    "jukiar nolaparodemirar",
    "si te salio este nombre te ganaste algo",
    "67",
    "Mi ex",
    "Migajear",
    "La extranio demasiado loco",
    "tuntunsahur",
    "BAD BUNNY BEIBEE",
    "Anuel brrr",
    "EN DONDE CAEMOS GENTE",
    "bellakitaaaaa",
    "Empanada Cósmica",
    "Arepa Nuclear",
    "Taco Cuántico",
    "Milanesa Espacial",
    "Maruchan Legendaria",
    "Pan con Queso",
    "Choripán Místico",
    "Guacamole Turbo",
    "Churrito Supremo",
    "Tamal Bélico",
    "Papas Fritas",
    "Salchicha Pro",
    "Flan Asesino",
    "Chupetín Táctico",
    "Café con Sal",
    "Sopa de Tornillos",
    "Yogur Vencido",
    "Quesito Oaxaca",
    "Cereal sin Leche",
    "Aguacate Ninja",
    "Plátano Maduro",
    "Pistacho Furioso",
    "Gelatina Radiactiva",
    "Hamburguesa Épica",
    "Panchito",
    "Frijolito Saltarín",
    "Mermelada Mágica",
    "Pollo con Tenis",
    "Chicharrón Crujiente",
    "Torta de Jamón",
    "Galleta Mordida",
    "Capibara Supremo",
    "Cuy Supersónico",
    "Llama Dramática",
    "Pingüino Táctico",
    "Ajolote Mamadísimo",
    "Gato Naranja",
    "Perro Salchicha",
    "Pollo Espía",
    "Chivo Loco",
    "Vaca Flotante",
    "Cerdo Volador",
    "Koala Belicista",
    "Paloma con Casco",
    "Cangrejo Navajero",
    "Oveja de Neón",
    "Patito de Hule",
    "Rana Galáctica",
    "Tortuga Turbo",
    "Camello Gamer",
    "Zorro Hacker",
    "Caracol Supersónico",
    "Ganso del Mal",
    "Mapache del Caos",
    "Lémur Bailarín",
    "Nutria Guerrera",
    "Panda Chiquito",
    "Delfín Espacial",
    "Tiburón Vegetariano",
    "Pulpo con Zapatos",
    "Camaleón Confundido",
    "Creeper Cariñoso",
    "Aldeano Tramposo",
    "Esqueleto Sniper",
    "Enderman Penoso",
    "Herobrine Falso",
    "Zombie Elegante",
    "Slime Gelatinoso",
    "Ghast Cantante",
    "Pico de Madera",
    "Diamante Trucho",
    "Obsidiana Blandita",
    "Netherite de Cartón",
    "Bloque de Tierra",
    "Antorcha sin Luz",
    "Horno con Prisa",
    "Cofre con Dientes",
    "Mesa de Trabajo",
    "Barco en Lava",
    "Poción de Sopa",
    "Manzana Dorada",
    "Golem Oxidado",
    "Wither Chiquito",
    "Dragón Vegetariano",
    "Blaze Apagado",
    "Araña con Patines",
    "Piglin Comerciante",
    "Silverfish Molesto",
    "Bruja Despistada",
    "Ajolote Azul",
    "Lobo Domesticado",
    "El Pepe Original",
    "Ete Sech",
    "Potaxio",
    "Tilín Legendario",
    "Pinchimono",
    "Tuki Tuki",
    "Chiquito pero Peligroso",
    "Bamban",
    "Chispita",
    "Wachín",
    "Firulais Pro",
    "Pocholo",
    "Chancleta Mortal",
    "Zapato Viejo",
    "Calcetín Perdido",
    "Tostadora Gamer",
    "Microondas Cuántico",
    "Ventilador Ruidoso",
    "Sartén Ninja",
    "Cacerola Espacial",
    "Noob Maestro",
    "Tryhard Mimido",
    "Lag de 999ms",
    "Ping de la NASA",
    "Manco pero Feliz",
    "F en el Chat",
    "GG Izi Pizi",
    "Speedrun Fallido",
    "Clutch o Ban",
    "Loot Sospechoso",
    "Hitbox Rota",
    "Spawn en el Techo",
    "Caída de 200 Bloques",
    "Parkour Imposible",
    "Shift Eterno",
    "Farmeo Nocturno",
    "AFK Durmiendo",
    "Bug o Feature",
    "Crasheo Inminente",
    "Alt + F4",
    "Respawn Infinito",
    "PC a 100 Grados",
    "RAM al 99%",
    "Shader que Derrite",
    "Chunk Congelado",
    "FPS en Decadencia",
    "Modpack Explosivo",
    "Sin Tarjeta Gráfica",
    "CPU Calentito",
    "Ventilador a Turbina",
    "No sé qué poner",
    "Instancia Secreta",
    "Borrador Final v3",
    "Ahora sí va en serio",
    "Proyecto Ultrasecreto",
    "Survival pero muero",
    "Aventura sin Rumbo",
    "Mundo Cuadrado",
    "Aquí no hay nada",
    "Por favor no borrar",
    "Cuidado con el Vacío",
    "Cosas de la Vida",
    "Minecraft 2 Beta",
    "La Última y a Dormir",
    "Un Bloque Más",
    "Qué Mirás Bobo",
    "Todo Tranqui",
    "Ta Potente",
    "Mucho Texto",
    "Vamo a Calmarno",
    "Confía en el Proceso",
    "Sin Miedo al Éxito",
    "Modo Tieso",
    "Poco se Habla",
    "Ni Tan Mal",
    "Pura Magia",
    "Tremendo Plot Twist",
    "Cine Absoluto",
    "Se viene la noche",
    "Casi me la creo",
    "Cachivache",
    "Zafarrancho",
    "Chirimoya Mágica",
    "Papanatas",
    "Tracatrá",
    "Chascarrillo",
    "Paparrucha",
    "Zarigüeya Espía",
    "Chirimbolo",
    "Tiquismiquis",
    "Despiporre",
    "Farandulero",
    "Pamplina Suprema",
    "Perendengue",
    "Trastabillo",
    "Balandro",
    "Zopenco Feliz",
    "Chambelán Cósmico",
    "Chispazo Láser",
    "Cataplum",
    "Error 404",
    "Objeto 42",
    "Sujeto de Pruebas",
    "Nivel 999",
    "Alpha 0.0.1",
    "Beta 777",
    "XP Negativa",
    "1 Solo FPS",
    "Coordenada Y=-64",
    "Seed Mágica",
    "Y la queso",
    "Puros Factos",
    "Cero Factos",
    "POV no sabes jugar",
    "Basadísimo",
    "Rizz Cósmico",
    "Rizzler Supremo",
    "Skibidi Toilet",
    "Mewing Master",
    "Fanum Tax",
    "Delulu pero Feliz",
    "Fantasmeo Total",
    "Puro Chismecito",
    "Quedé Clown",
    "Quedé Tieso",
    "Es Cine 🚬",
    "Devoraste Reina",
    "Serviste y no Dejaste Nada",
    "No me quemeees",
    "Qué bendición",
    "Es hoy es hoy",
    "Se cancela todo",
    "Literalmente yo",
    "Momento Humilde",
    "Mi primera chamba",
    "Le sabe a la chamba",
    "Dormir es de cobardes",
    "Cero drama",
    "A mimir",
    "Glow Up Legendario",
    "Bro momento",
    "No te tocaba carnal",
    "Te falta calle",
    "Fino señores 🍷",
    "Facha pura",
    "Alta facha",
    "Ta potente la cosa",
    "Sin contexto",
    "Tremendo bait",
    "Caí en el bait",
    "Mucho texto señores",
    "Trolleo épico",
    "Maneras de morir",
    "Soy ese",
    "Soy esa",
    "No la contés",
    "Turbio",
    "Muy turbio",
    "Contexto te la comes",
    "El que tenga miedo que no nazca",
    "Ese compa ya está muerto",
    "Se logró gente",
    "No soportaron",
    "Soporten panzonas",
    "Aesthetic pero humilde",
    "Coquette bélico",
    "Ghosting cuántico",
    "Red flag andante",
    "Green flag total",
    "Tusa legendaria",
    "Morat me destruyó",
    "Ferxxo 100",
    "Travesuras nocturnas",
    "Gatita sandunguera",
    "Pekepop",
    "Que viva el amor",
    "Situationship crónica",
    "Es mi imperio romano",
    "Manifestando diamantes",
    "Vibras misteriosas",
    "Modo diablo",
    "Anashe",
    "Nasheee",
    "Insta o qué",
    "Pasa ig",
    "De una papu",
    "Dou",
    "Buenardo",
    "Malardo",
    "Rancio",
    "Turbina",
    "Picante",
    "De chill bro",
    "Puro chill",
    "Tranqui tronco",
    "Ta joya",
    "Joya nunca taxi",
    "Cheto mal",
    "Chetardo",
    "Vamo a calmarno che",
    "Ke personajes",
    "Biza session",
    "Pa tipos como tú",
    "Monotonía",
    "Despechá",
    "Motomami",
    "Saoko papi saoko",
    "Quédate que las noches",
    "Tití me preguntó",
    "Me porto bonito",
    "Efecto Bad Bunny",
    "Bebesita",
    "Real hasta la muerte",
    "Brrr de Anuel",
    "Los dioses del trap",
    "La combi completa",
    "Dale a tu cuerpo alegría",
    "Aserejé ja de je",
    "Tusa con shaders",
    "Gatita gangster",
    "Flow pesao",
    "Poco se habla de esto bro",
    "Gente que le sabe",
    "Unos mates y a jugar",
    "El mate no se mancha",
    "La Scaloneta",
    "Muchachos nos volvimos a ilusionar",
    "Andá pa allá bobo",
    "Dibu te come",
    "Mirá que te como",
    "Paso a paso Mostaza",
    "Elijo creer",
    "La pelota no se mancha",
    "Spreen modo tryhard",
    "Auronplay calvo",
    "Ibai gritando",
    "Rubius enojado",
    "IlloJuan y Spok",
    "Luzu modo villano",
    "Vegetta777 morado",
    "Willyrex y los golems",
    "Fargan tramposo",
    "Staxx francotirador",
    "Karmaland vibes",
    "Tortillaland caos",
    "Dedsafio extremo",
    "Quackity pato",
    "Rivers velada",
    "Roier chismoso",
    "ElMariana en apuros",
    "Aldeano con esmeraldas",
    "Clutch en el último segundo",
    "Waterdrop a 1 corazón",
    "Waterdrop fallido",
    "MLG con telaraña",
    "MLG con barco",
    "Pico con Fortuna III",
    "Pico con Toque de Seda",
    "Espada con Aspecto Ígneo",
    "Arco con Infinidad",
    "Caña de pescar OP",
    "Tridente volador",
    "Élitros con cohetes",
    "Armadura de cuero teñida",
    "Templo del desierto con TNT",
    "Minas abandonadas sin antorchas",
    "Fortaleza del Nether perdida",
    "Bastión con Piglins brutos",
    "Ciudad del End flotante",
    "Caja de Shulker llena",
    "Tótem del no morir",
    "Tótem gastado al pedo",
    "Beacon piramidal",
    "Granja de hierro rota",
    "Granja de aldeanos rebeldes",
    "Granja de caña infinita",
    "Redstone que no entiendo",
    "Circuito que explota",
    "Pistón pegajoso rebelde",
    "Observador observando",
    "Repetidor a 4 ticks",
    "Comparador confundido",
    "Tolva atascada",
    "Dispenser con flechas",
    "Spawn point en cama rota",
    "Cama explotada en el Nether",
    "Dormir en el End",
    "Pesadilla con Phantoms",
    "Warden ciego pero huele",
    "Chillidos del Sculk",
    "Ancient City en sigilo",
    "Perro sentado desde 2015",
    "Lobo con armadura",
    "Gato asustando creepers",
    "Llama escupidora",
    "Caballo esqueleto",
    "Gólem defendiendo aldea",
    "Aldeano nitwit vago",
    "Zombi en la puerta",
    "Esqueleto montado en araña",
    "Jockey de la muerte",
    "Pollo montado por zombi",
    "Vindicator con hacha",
    "Evoker con cocodrilos",
    "Invasión a la aldea",
    "Efecto Mal Presagio",
    "Ojo de Ender roto",
    "Portal al Nether chueco",
    "Esquinas del portal con tierra",
    "Obsidiana picada a mano",
    "Pico de oro gastado en 3 segundos",
    "Armadura de cota de malla",
    "Bloque de comandos secreto",
    "Modo espectador activado",
    "F3 para no perderse",
    "Coordenadas anotadas en papel",
    "Papel con coordenadas perdido",
    "Mundo hardcodeado",
    "Hardcore un solo corazón",
    "Murió por caída tonta",
    "Murió por grava traicionera",
    "Grava cayendo en la cabeza",
    "Lava escondida tras diamante",
    "Diamante cayó a la lava",
    "F por ese diamante",
    "Todo por un carbón",
    "Buscando cobre para nada",
    "Para qué sirve el cobre",
    "Lapis para encantar",
    "Nivel 30 desperdiciado",
    "Maldición de Ligadura",
    "Maldición de Desaparición",
    "Libro con Espinas III",
    "Mending para siempre",
    "Reparación infinita",
    "El Chavo en el barril",
    "Don Ramón pagando la renta",
    "La vieja chancluda",
    "No te doy otra no más porque",
    "Fue sin querer queriendo",
    "Se me chispoteó",
    "Chanfle",
    "Qué cosas no",
    "Ya nos exhibiste",
    "Afedo camate pofavo",
    "No me quiero ir señor Stark",
    "Homero durmiendo",
    "Don Cangrejo tacaño",
    "Bob Esponja cavernícola",
    "Patricio estrella sabia",
    "Calamardo amargado",
    "Plankton robando la fórmula",
    "Shrek buhonero",
    "Burro parlanchín",
    "Gato con botas ojos tiernos",
    "Lord Farquaad petiso",
    "Hércules de bolsillo",
    "Meme de Spider-Man señalando",
    "Traigan las carretas",
    "Ay caramba",
    "D'oh de Homero",
    "Excelente dijo Burns",
    "Plan dental Lisa necesita frenos",
    "Hable más fuerte que tengo una toalla",
    "Mira ese potencial",
    "Vaya eso explica muchas cosas",
    "Acaso yo soy el malo",
    "No veo fallas en su lógica",
    "Un clásico",
    "Maravillosa jugada",
    "El futuro es hoy oíste viejo",
    "Tengo miedo pero voy",
    "Susto o gusto",
    "Me atrapaste es cine",
    "Parece chiste pero es anécdota",
    "Dios le da sus peores batallas",
    "Mi momento ha llegado",
    "Bueno vamo a juga",
    "Aguantaaaa",
    "Pará la mano",
    "Qué rompimos",
    "No me la container",
    "De película",
    "Ni tan mal che",
    "Un lujo asiático",
    "Tapa de empanada",
    "Molinete trabado",
    "Subsidio de carbón",
    "Inflación de diamantes",
    "FMI de aldeanos",
    "Monopolio de esmeraldas",
    "Pyme de madera",
    "AFIP tocando la puerta",
    "Caja de ahorros en cofres",
    "Impuesto a los mods",
    "Sin saldo en la SUBE",
    "Boleto picado",
    "Colectivo lleno",
    "Parada fantasma",
    "Remisero con anécdotas",
    "Taxi con cumbia",
    "Radio con interferencia",
    "Temazo del 2010",
    "Reggaeton viejito",
    "Cumbia villera con mods",
    "Trap pesado",
    "Autotune al mango",
    "Beat de Bizarrap",
    "Drop sucio",
    "Soltá el bajo",
    "Bajo distorsionado",
    "Sonido saturado",
    "Micrófono de 2 pesos",
    "Auriculares con cinta",
    "Cable pelado",
    "PC armada con cartón",
    "Gabinete con ventilador de pie",
    "Mouse con bola sucia",
    "Teclado pegajoso",
    "Monitor 4:3 estirado",
    "Resolución 800x600",
    "Gráficos integrados sufriendo",
    "Intel Celeron dando la vida",
    "Placa de video tostada",
    "Pasta térmica de pasta dental",
    "Overclock casero",
    "Fuente genérica con pirotecnia",
    "Pantallazo azul nostálgico",
    "Reinicio forzado",
    "Windows actualizando al 99%",
    "Disco al 100%",
    "Limpiando con CCleaner",
    "Desfragmentando la vida",
    "Virus de Ares",
    "Descargando link 1 mega",
    "Link caído resubir por favor",
    "Parte 4 corrupta",
    "Contraseña del rar incorrecta",
    "Trolleado por WinRAR",
    "Comprar licencia de WinRAR jamás",
    "Crack no me abre",
    "Desactivar antivirus primero",
    "Funciona 100% real no fake",
    "Link sin acortador",
    "Medias de abuela",
    "Sopa fría",
    "Taza rota",
    "Mate lavado",
    "Café recalentado",
    "Pan de ayer",
    "Bizcochitos de grasa",
    "Facturas con dulce de leche",
    "Tortafritas en lluvia",
    "Día de lluvia y Minecraft",
    "Nostalgia del 2012",
    "Servidor hamachi no conecta",
    "Pasame tu IP de Hamachi",
    "Luz azul de Hamachi",
    "Tunneling relay error",
    "No me sale el server",
    "Abrile los puertos al router",
    "Reiniciá el módem",
    "Desconecta el cable",
    "El vecino cambió la clave wifi",
    "Robando wifi a 1 barrita",
    "Datos móviles en agonía",
    "Modo avión activado",
    "Sin cobertura",
    "Batería al 1%",
    "Cargador en ángulo raro",
    "Pantalla rota pero sirve",
    "Funda amarillenta",
    "Protector astillado",
    "Pegado con chicle",
    "Atado con alambre",
    "Lo barato sale caro",
    "Lo importante es divertirse",
    "El verdadero tesoro son los amigos",
    "Los mods que hicimos en el camino",
    "Fin de la transmisión",
];

fn random_custom_instance_name() -> String {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos() as usize);
    let step = COUNTER.fetch_add(1, Ordering::Relaxed);
    let idx = (nanos.wrapping_add(step.wrapping_mul(131))) % RANDOM_INSTANCE_NAMES.len();
    RANDOM_INSTANCE_NAMES[idx].to_owned()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Create,
    Edit,
    Export,
    Copy,
}

enum ResultMessage {
    Versions(Vec<String>),
    Java(Vec<(u32, String)>),
    Majors(usize, Result<Vec<u32>, String>),
    Builds((usize, u32), Result<Vec<JavaBuild>, String>),
    Loaders(String, LoaderSet),
    Packs(PackSearch, Result<Catalog, String>),
    PackDetails(String, Details),
    PackImage(String, Option<image::RgbaImage>),
    PackMedia(String, Vec<(String, image::RgbaImage)>),
    Thumbnails((PackSearch, usize), Vec<(String, image::RgbaImage)>),
    Progress(String),
    Saved(Result<(PathBuf, String), String>),
    ExportProgress(String, Option<f32>),
    ExportDone(Result<String, String>),
}

type LoaderSet = [Result<Vec<LoaderVersion>, String>; 4];

#[derive(Clone, PartialEq, Eq)]
struct PackSearch {
    provider: Provider,
    query: String,
    minecraft: String,
}

struct PackState {
    query: String,
    filter: String,
    provider: Provider,
    filter_open: bool,
    page: usize,
    selected: usize,
    next_selection: Option<(usize, usize)>,
    release: usize,
    gallery: Gallery,
    release_open: bool,
    search_key: Option<PackSearch>,
    running: bool,
    search_after: Option<Instant>,
    catalog: Option<Catalog>,
    search_error: Option<(PackSearch, String)>,
    automatic_name: String,
    detail_key: Option<String>,
    detail_running: bool,
    detail: Option<Details>,
    snapshot_hero: Option<(String, TextureHandle)>,
    media_key: Option<String>,
    media_running: bool,
    media_images: Vec<(String, image::RgbaImage)>,
    media_textures: HashMap<String, TextureHandle>,
    thumbnail_key: Option<(PackSearch, usize)>,
    thumbnail_running: bool,
    thumbnail_attempted: bool,
    thumbnail_images: Vec<(String, image::RgbaImage)>,
    thumbnails: HashMap<String, TextureHandle>,
    lightbox_requested: std::collections::HashSet<String>,
}

impl Default for PackState {
    fn default() -> Self {
        Self {
            query: String::new(),
            filter: String::new(),
            provider: Provider::CurseForge,
            filter_open: false,
            page: 0,
            selected: 0,
            next_selection: None,
            release: 0,
            gallery: Gallery::default(),
            release_open: false,
            search_key: None,
            running: false,
            search_after: None,
            catalog: None,
            search_error: None,
            automatic_name: "Mi instancia".into(),
            detail_key: None,
            detail_running: false,
            detail: None,
            snapshot_hero: None,
            media_key: None,
            media_running: false,
            media_images: Vec::new(),
            media_textures: HashMap::new(),
            thumbnail_key: None,
            thumbnail_running: false,
            thumbnail_attempted: false,
            thumbnail_images: Vec::new(),
            thumbnails: HashMap::new(),
            lightbox_requested: std::collections::HashSet::new(),
        }
    }
}

impl PackState {
    fn key(&self) -> PackSearch {
        PackSearch {
            provider: self.provider,
            query: self.query.trim().into(),
            minecraft: self.filter.clone(),
        }
    }
    fn projects(&self) -> &[Project] {
        self.catalog
            .as_ref()
            .map_or(&[], |catalog| catalog.projects.as_slice())
    }
    fn project(&self) -> Option<&Project> {
        self.projects().get(self.selected)
    }
    fn release(&self) -> Option<&modpacks::Release> {
        self.detail
            .as_ref()?
            .versions
            .as_ref()
            .ok()?
            .get(self.release)
    }
    fn reset_detail(&mut self) {
        self.detail_key = None;
        self.detail = None;
        self.release = 0;
        self.release_open = false;
        self.gallery.reset();
        self.media_key = None;
        self.media_images.clear();
        self.media_textures.clear();
    }

    fn activate(&mut self, key: PackSearch, catalog: Catalog) {
        self.page = 0;
        self.selected = 0;
        self.next_selection = None;
        self.snapshot_hero = None;
        self.reset_detail();
        self.search_error = None;
        if let Some(detail) = catalog.first_details()
            && let Some(project) = catalog.projects.first()
        {
            if !detail.body.is_empty() {
                self.detail_key = Some(pack_detail_key(project, &key.minecraft));
            }
            self.detail = Some(detail);
        }
        self.catalog = Some(catalog);
        self.search_key = Some(key);
        self.thumbnail_key = None;
    }
}

fn pack_detail_key(project: &Project, minecraft: &str) -> String {
    format!("{}:{}:{minecraft}", project.provider.label(), project.id)
}

pub(super) struct Dialog {
    pub mode: Mode,
    source: Option<Instance>,
    original: Draft,
    draft: Draft,
    custom: bool,
    query: String,
    packs: PackState,
    version_drag_origin: Option<f32>,
    version_drag_position: f32,
    version_wheel: f32,
    custom_name: String,
    pack_name: String,
    sender: String,
    recipient: String,
    export_progress: Option<f32>,
    export_cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    error: String,
    is_error: bool,
    busy: bool,
    boost_info_pinned: bool,
    java_recommended: bool,
    java: Option<Vec<(u32, String)>>,
    java_refreshing: bool,
    java_vendor: usize,
    java_major: Option<u32>,
    java_pick_latest: bool,
    java_major_anchor: Option<(usize, u32, usize)>,
    java_majors: HashMap<usize, Option<Result<Vec<u32>, String>>>,
    java_builds: HashMap<(usize, u32), Option<Result<Vec<JavaBuild>, String>>>,
    java_icons: Option<Vec<TextureHandle>>,
    versions: Vec<String>,
    loader_versions: HashMap<String, LoaderSet>,
    loader_request: Option<String>,
    art: Option<Art>,
    art_picker: Option<instance_art::Picker>,
    art_tube: Option<crate::crt::Tube>,
    art_files: Option<std::sync::Arc<tempfile::TempDir>>,
    drag_offset: egui::Vec2,
    gallery_lightbox: bool,
    tx: mpsc::Sender<ResultMessage>,
    rx: mpsc::Receiver<ResultMessage>,
    wake: EventLoopProxy<()>,
}

struct Art {
    cover: TextureHandle,
    icon: TextureHandle,
    icon_plate: TextureHandle,
    symbols: TextureHandle,
    controls: TextureHandle,
    platforms: [TextureHandle; 2],
}

impl Art {
    fn new(ctx: &egui::Context, draft: &Draft, source: Option<&Instance>) -> Self {
        let cover = draft
            .cover
            .as_ref()
            .and_then(|path| read_image(path, 1280))
            .or_else(|| source.and_then(|inst| read_image(&instances::cover_path(inst), 1280)))
            .or_else(|| {
                if source.is_some() {
                    return None;
                }
                let (_, bytes) = ArtKind::Cover.file_bytes(ArtKind::Cover.index(CREATE_COVER)?)?;
                Some(image::load_from_memory(&bytes).ok()?.to_rgba8())
            })
            .unwrap_or_else(|| {
                image::load_from_memory(include_bytes!("../home/instance-cover.jpg"))
                    .unwrap()
                    .to_rgba8()
            });
        let icon = draft
            .icon
            .as_ref()
            .and_then(|path| read_image(path, 192))
            .or_else(|| {
                source
                    .and_then(|inst| inst.icon_path.as_ref())
                    .and_then(|p| read_image(Path::new(p), 192))
            })
            .unwrap_or_else(|| {
                image::load_from_memory(include_bytes!("../home/instance-grass.png"))
                    .unwrap()
                    .to_rgba8()
            });
        let symbols = image::load_from_memory(include_bytes!("../home/instance-icons.png"))
            .unwrap()
            .to_rgba8();
        let controls = image::load_from_memory(include_bytes!("../home/instance-controls.png"))
            .unwrap()
            .to_rgba8();
        let platforms = [
            include_bytes!("../home/modpack-catalog/curseforge.png").as_slice(),
            include_bytes!("../home/modpack-catalog/modrinth.png").as_slice(),
        ]
        .map(|bytes| {
            let image = image::load_from_memory(bytes)
                .unwrap()
                .thumbnail(40, 40)
                .to_rgba8();
            load_image(
                ctx,
                "modpack-platform",
                &image,
                egui::TextureOptions::LINEAR,
            )
        });
        Self {
            cover: load_image(ctx, "instance-cover", &cover, egui::TextureOptions::LINEAR),
            icon: load_image(ctx, "instance-icon", &icon, egui::TextureOptions::NEAREST),
            icon_plate: load_image(
                ctx,
                "instance-icon-plate",
                &image::load_from_memory(include_bytes!("instance-icon-plate.png")).unwrap().to_rgba8(),
                egui::TextureOptions::LINEAR,
            ),
            symbols: load_image(
                ctx,
                "instance-symbols",
                &symbols,
                egui::TextureOptions::LINEAR,
            ),
            controls: load_image(
                ctx,
                "instance-controls",
                &controls,
                egui::TextureOptions::LINEAR,
            ),
            platforms,
        }
    }
    fn symbol(&self, p: &Painter, atlas: usize, center: Pos2, width: f32, tint: C) {
        Self::atlas_symbol(p, &self.symbols, atlas, center, width, tint);
    }
    fn control(&self, p: &Painter, atlas: usize, center: Pos2, width: f32, tint: C) {
        Self::atlas_symbol(p, &self.controls, atlas, center, width, tint);
    }
    fn atlas_symbol(
        p: &Painter,
        texture: &TextureHandle,
        atlas: usize,
        center: Pos2,
        width: f32,
        tint: C,
    ) {
        let cell = 1. / (texture.size()[0] as f32 / 72.);
        let src = Rect::from_min_max(
            pos2((atlas as f32 + 1. / 12.) * cell, 1. / 12.),
            pos2((atlas as f32 + 11. / 12.) * cell, 11. / 12.),
        );
        p.image(
            texture.id(),
            Rect::from_center_size(center, vec2(width, width)),
            src,
            tint,
        );
    }
}
fn read_image(path: &Path, max: u32) -> Option<image::RgbaImage> {
    if path.metadata().ok()?.len() > 32 * 1024 * 1024 {
        return None;
    }
    storage::rgba(&std::fs::read(path).ok()?, max)
}

impl Dialog {
    pub fn new(mode: Mode, source: Option<Instance>, sender: String, wake: EventLoopProxy<()>) -> Self {
        let draft = Draft::new(source.as_ref());
        let java_vendor = draft
            .java_runtime
            .as_ref()
            .and_then(|rt| JAVA_VENDORS.iter().position(|v| v.id == rt.vendor))
            .or_else(|| {
                let mut probe = draft.java.to_ascii_lowercase();
                if let Some(src) = source.as_ref() {
                    probe.push(' ');
                    probe.push_str(&src.java_vendor.to_ascii_lowercase());
                }
                let id = if probe.contains("zulu") || probe.contains("azul") {
                    Some("zulu")
                } else if probe.contains("adoptium") || probe.contains("temurin") || probe.contains("eclipse") {
                    Some("adoptium")
                } else if probe.contains("jetbrains") || probe.contains("jbr") || probe.contains("jvmika") {
                    Some("jetbrains")
                } else if probe.contains("mojang") || probe.contains("microsoft") || probe.contains("java-runtime-") {
                    Some("mojang")
                } else {
                    None
                };
                id.and_then(|id| JAVA_VENDORS.iter().position(|v| v.id == id))
            })
            .unwrap_or(0);
        let java_major = draft.java_runtime.as_ref().map(|rt| rt.major).or_else(|| {
            source
                .as_ref()
                .and_then(|src| src.java_version.as_deref())
                .and_then(|v| v.trim().strip_prefix("Java").unwrap_or(v).trim().split('.').next())
                .and_then(|n| n.parse::<u32>().ok())
                .filter(|&n| n > 0)
        });
        let java_recommended =
            java_major.is_none_or(|major| major == instances::recommended_java(&draft.version));
        let (tx, rx) = mpsc::channel();
        let mut result = Self {
            mode,
            source,
            original: draft.clone(),
            custom: matches!(mode, Mode::Copy | Mode::Edit),
            query: String::new(),
            packs: PackState::default(),
            version_drag_origin: None,
            version_drag_position: 0.,
            version_wheel: 0.,
            custom_name: if mode == Mode::Create {
                random_custom_instance_name()
            } else {
                draft.name.clone()
            },
            pack_name: draft.name.clone(),
            draft,
            sender,
            recipient: String::new(),
            export_progress: None,
            export_cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            error: String::new(),
            is_error: false,
            busy: false,
            boost_info_pinned: false,
            java_recommended,
            java: None,
            java_refreshing: false,
            java_vendor,
            java_major,
            java_pick_latest: mode == Mode::Create,
            java_major_anchor: None,
            java_majors: HashMap::new(),
            java_builds: HashMap::new(),
            java_icons: None,
            versions: FALLBACK_VERSIONS.map(str::to_owned).to_vec(),
            loader_versions: HashMap::new(),
            loader_request: None,
            art: None,
            art_picker: None,
            art_tube: None,
            art_files: None,
            drag_offset: egui::Vec2::ZERO,
            gallery_lightbox: false,
            tx,
            rx,
            wake,
        };
        if mode == Mode::Copy {
            result.draft.name = format!(
                "{} (Copia)",
                result.draft.name.chars().take(42).collect::<String>()
            );
            if let Some(source) = result.source.as_ref() {
                result.draft.cover = Some(instances::cover_path(source)).filter(|p| p.is_file());
                result.draft.icon = source
                    .icon_path
                    .as_deref()
                    .map(PathBuf::from)
                    .filter(|p| p.is_file());
            }
        }
        if mode == Mode::Create {
            result.open_pack_catalog();
            result.sync_pack_name();
        }
        if mode != Mode::Export {
            result.background(|| ResultMessage::Versions(instances::versions()));
            if result.custom {
                result.refresh_java();
            }
        }
        result
    }

    fn background(&self, f: impl FnOnce() -> ResultMessage + Send + 'static) {
        let tx = self.tx.clone();
        let wake = self.wake.clone();
        std::thread::spawn(move || {
            if tx.send(f()).is_ok() {
                let _ = wake.send_event(());
            }
        });
    }
    fn refresh_java(&mut self) {
        if self.java_refreshing {
            return;
        }
        self.java_refreshing = true;
        self.background(|| ResultMessage::Java(instances::java_installations()));
    }
    pub fn busy(&self) -> bool {
        self.busy
    }

    pub(super) fn picker_layer() -> egui::LayerId {
        instance_art::Picker::layer()
    }

    fn paint_gallery_lightbox(
        &mut self,
        ctx: &egui::Context,
        view: Rect,
        transform: egui::emath::TSTransform,
    ) {
        let mut shots: Vec<String> = self
            .packs
            .project()
            .map(|project| {
                self.packs
                    .detail
                    .as_ref()
                    .map(|d| d.gallery.as_slice())
                    .unwrap_or(&project.gallery)
                    .iter()
                    .filter(|url| **url != project.icon)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        let fallback_artwork = self.packs.project().and_then(|p| self.packs.thumbnails.get(&p.id)).cloned();
        if shots.is_empty()
            && let Some(project) = self.packs.project()
            && !project.icon.is_empty()
        {
            shots.push(project.icon.clone());
        }
        let count = shots.len().max(usize::from(fallback_artwork.is_some()));
        if count == 0 {
            self.gallery_lightbox = false;
            return;
        }
        let empty_thumbs = HashMap::new();
        let frame = self.packs.gallery.frame(
            ctx,
            &shots,
            None,
            &empty_thumbs,
            false,
        );
        if let Some(url) = frame.request {
            self.packs.lightbox_requested.insert(url.clone());
            self.background(move || {
                let image = modpacks::artwork(&url, 1920);
                ResultMessage::PackImage(url, image)
            });
        }
        let missing: Vec<String> = shots
            .iter()
            .filter(|url| {
                self.packs.gallery.cached_full(url).is_none()
                    && self.packs.lightbox_requested.insert((*url).clone())
            })
            .cloned()
            .collect();
        if !missing.is_empty() {
            let tx = self.tx.clone();
            let wake = self.wake.clone();
            std::thread::spawn(move || {
                std::thread::scope(|s| {
                    for url in missing {
                        let tx = tx.clone();
                        let wake = wake.clone();
                        s.spawn(move || {
                            let image = modpacks::artwork(&url, 1920);
                            if tx.send(ResultMessage::PackImage(url, image)).is_ok() {
                                let _ = wake.send_event(());
                            }
                        });
                    }
                });
            });
        }
        let missing: Vec<String> = shots
            .iter()
            .filter(|url| self.packs.lightbox_requested.insert((*url).clone()))
            .cloned()
            .collect();
        if !missing.is_empty() {
            let tx = self.tx.clone();
            let wake = self.wake.clone();
            std::thread::spawn(move || {
                std::thread::scope(|s| {
                    for url in missing {
                        let tx = tx.clone();
                        let wake = wake.clone();
                        s.spawn(move || {
                            let image = modpacks::artwork(&url, 1920);
                            if tx.send(ResultMessage::PackImage(url, image)).is_ok() {
                                let _ = wake.send_event(());
                            }
                        });
                    }
                });
            });
        }
        let idx = frame.index.min(count - 1);
        let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("pack-gallery-lightbox"));
        ctx.set_transform_layer(layer, transform);

        let mut close = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let mut pick: Option<usize> = None;
        if count > 1 {
            if ctx.input(|i| i.key_pressed(egui::Key::ArrowLeft)) {
                pick = Some((idx + count - 1) % count);
            } else if ctx.input(|i| i.key_pressed(egui::Key::ArrowRight)) {
                pick = Some((idx + 1) % count);
            }
        }

        egui::Area::new(layer.id)
            .order(layer.order)
            .fixed_pos(view.min)
            .default_size(view.size())
            .movable(false)
            .constrain(false)
            .show(ctx, |ui| {
                ui.set_min_size(view.size());
                let p = ui.painter().clone();
                p.rect_filled(view, 0., C::from_black_alpha(232));
                let backdrop_hit = ui.interact(view, ui.id().with("lb-backdrop"), Sense::click());

                // Top-center counter (e.g. "6/14")
                label(
                    &p,
                    pos2(view.center().x, view.top() + 30.),
                    Align2::CENTER_CENTER,
                    &format!("{}/{}", idx + 1, count),
                    18.,
                    true,
                    C::from_rgb(241, 245, 249),
                );

                // Top-right circular close button (X)
                let close_r = Rect::from_center_size(
                    pos2(view.right() - 36., view.top() + 34.),
                    vec2(46., 46.),
                );
                let close_hit = ui.interact(close_r, ui.id().with("lb-close"), Sense::click());
                p.circle_filled(
                    close_r.center(),
                    23.,
                    C::from_white_alpha(if close_hit.hovered() { 56 } else { 30 }),
                );
                let xc = close_r.center();
                let xst = Stroke::new(2.4, WHITE);
                p.line_segment([xc + vec2(-7.5, -7.5), xc + vec2(7.5, 7.5)], xst);
                p.line_segment([xc + vec2(7.5, -7.5), xc + vec2(-7.5, 7.5)], xst);
                if close_hit.clicked() {
                    close = true;
                }

                // Main image area (scaled to fill viewport preserving aspect ratio)
                let thumb_h = 64.;
                let strip_h = if count > 1 { 86. } else { 28. };
                let max_w = (view.width() - 180.).max(320.);
                let max_h = (view.height() - 68. - strip_h - 24.).max(240.);

                let active_tex = shots
                    .get(idx)
                    .and_then(|url| self.packs.gallery.cached_full(url))
                    .or(frame.texture.as_ref())
                    .or(fallback_artwork.as_ref());
                let img_rect = if let Some(tex) = active_tex {
                    let ts = tex.size_vec2();
                    let scale = (max_w / ts.x.max(1.)).min(max_h / ts.y.max(1.)).min(1.0);
                    let disp = ts * scale;
                    let r = Rect::from_center_size(
                        pos2(view.center().x, view.top() + 64. + max_h * 0.5),
                        disp,
                    );
                    p.image(tex.id(), r, UV, WHITE);
                    r
                } else {
                    let r = Rect::from_center_size(
                        pos2(view.center().x, view.top() + 64. + max_h * 0.5),
                        vec2(max_w.min(720.), max_h.min(405.)),
                    );
                    p.rect_filled(r, 10., C::from_rgb(14, 12, 34));
                    label(
                        &p,
                        r.center(),
                        Align2::CENTER_CENTER,
                        "Cargando en máxima calidad…",
                        15.,
                        true,
                        MUTED,
                    );
                    r
                };

                // Left / Right circular arrow buttons
                if count > 1 {
                    let prev_r = Rect::from_center_size(
                        pos2(view.left() + 44., img_rect.center().y),
                        vec2(52., 52.),
                    );
                    let next_r = Rect::from_center_size(
                        pos2(view.right() - 44., img_rect.center().y),
                        vec2(52., 52.),
                    );

                    for (r, is_prev, id_s) in [(prev_r, true, "lb-prev"), (next_r, false, "lb-next")] {
                        let hit = ui.interact(r, ui.id().with(id_s), Sense::click());
                        p.circle_filled(
                            r.center(),
                            26.,
                            C::from_white_alpha(if hit.hovered() { 56 } else { 30 }),
                        );
                        let c = r.center();
                        let dx = if is_prev { -4.5 } else { 4.5 };
                        let st = Stroke::new(2.6, WHITE);
                        p.line_segment([c + vec2(-dx, -9.), c + vec2(dx, 0.)], st);
                        p.line_segment([c + vec2(dx, 0.), c + vec2(-dx, 9.)], st);
                        if hit.clicked() {
                            pick = Some(if is_prev {
                                (idx + count - 1) % count
                            } else {
                                (idx + 1) % count
                            });
                        }
                    }

                    // Bottom thumbnail strip (protect entire strip + gap above/between thumbnails from accidental close clicks)
                    let thumb_w = 104.;
                    let gap = 10.;
                    let total_w = count as f32 * thumb_w + (count - 1) as f32 * gap;
                    let strip_r = Rect::from_min_max(
                        pos2(view.left() + 20., view.bottom() - strip_h),
                        pos2(view.right() - 20., view.bottom() - 10.),
                    );
                    let strip_guard = Rect::from_min_max(
                        pos2(view.left(), (strip_r.top() - 20.).max(img_rect.bottom())),
                        view.max,
                    );
                    let _ = ui.interact(strip_guard, ui.id().with("lb-strip-guard"), Sense::click());
                    ui.scope_builder(egui::UiBuilder::new().max_rect(strip_r), |ui| {
                        egui::ScrollArea::horizontal()
                            .id_salt("lb-thumbs")
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                let pad = ((strip_r.width() - total_w) * 0.5).max(0.);
                                let row = ui.allocate_space(vec2(total_w + pad * 2., thumb_h)).1;
                                let painter = ui.painter();
                                for i in 0..count {
                                    let tile = Rect::from_min_size(
                                        pos2(row.left() + pad + i as f32 * (thumb_w + gap), row.top()),
                                        vec2(thumb_w, thumb_h),
                                    );
                                    let hit = ui.interact(tile, ui.id().with(("lb-th", i)), Sense::click());
                                    let selected = i == idx;
                                    let tex = shots
                                        .get(i)
                                        .and_then(|url| self.packs.media_textures.get(url))
                                        .or_else(|| selected.then_some(frame.texture.as_ref()).flatten());
                                    painter.rect_filled(tile, 3., FIELD);
                                    if let Some(t) = tex {
                                        image_fill(painter, t, tile, 3.);
                                    }
                                    if !selected && !hit.hovered() {
                                        painter.rect_filled(tile, 3., C::from_black_alpha(110));
                                    }
                                    painter.rect_stroke(
                                        tile,
                                        3.,
                                        Stroke::new(
                                            if selected { 1.6 } else { 1. },
                                            if selected {
                                                WHITE
                                            } else {
                                                C::from_white_alpha(40)
                                            },
                                        ),
                                        StrokeKind::Inside,
                                    );
                                    if hit.clicked() {
                                        pick = Some(i);
                                    }
                                }
                            });
                    });
                }

                // Close when clicking on dark backdrop outside image/controls
                let _ = ui.interact(img_rect, ui.id().with("lb-img"), Sense::click());
                if backdrop_hit.clicked() {
                    close = true;
                }
            });

        if let Some(i) = pick {
            self.packs.gallery.pick(i);
            ctx.request_repaint();
        }
        if close {
            self.gallery_lightbox = false;
            ctx.request_repaint();
        }
    }

    pub(super) fn close_art_picker(&mut self) -> bool {
        if let Some(tube) = &mut self.art_tube {
            tube.close(Instant::now());
            return true;
        }
        self.art_picker.take().is_some()
    }

    pub(super) fn picker_frame(&self, now: Instant) -> Option<crate::crt::Frame> {
        self.art_tube.as_ref().map(|tube| tube.frame(now))
    }

    pub(super) fn picker_presented(&mut self, now: Instant) {
        if let Some(tube) = &mut self.art_tube {
            tube.presented(now);
        }
    }

    pub(super) fn tick_picker(&mut self, now: Instant) -> bool {
        // Keep the resting tube until the picker closes. Discarding it at
        // the end of the power-on effect would skip power-off on settled pickers.
        if !self.art_tube.as_ref().is_some_and(|tube| tube.finished(now)) { return false; }
        self.art_picker = None;
        self.art_tube = None;
        true
    }

    pub(super) fn picker_blocks_input(&self, now: Instant) -> bool {
        self.art_tube.as_ref().is_some_and(|tube| tube.closing() || tube.opening_before(now, 0.42))
    }

    fn open_art_picker(&mut self, kind: ArtKind, reduced_motion: bool) {
        let preset = match kind {
            ArtKind::Cover => self.draft.cover_preset.as_deref(),
            ArtKind::Icon => self.draft.icon_preset.as_deref().or_else(|| {
                (self.custom
                    && self.draft.icon.is_none()
                    && self.source.as_ref().is_none_or(|s| s.icon_path.is_none()))
                .then_some("grass_block_side")
            }),
        };
        self.art_picker = Some(instance_art::Picker::new(kind, preset));
        self.art_tube = (!reduced_motion).then(|| crate::crt::Tube::new(false));
    }

    fn prepare_art_preset(&mut self, kind: ArtKind, index: usize) -> Option<(PathBuf, String)> {
        let preset = kind.name(index)?;
        let (ext, bytes) = kind.file_bytes(index)?;
        if self.art_files.is_none() {
            self.art_files = Some(std::sync::Arc::new(tempfile::tempdir().ok()?));
        }
        let path = self
            .art_files
            .as_ref()?
            .path()
            .join(format!("{preset}.{ext}"));
        std::fs::write(&path, bytes).ok()?;
        Some((path, preset.into()))
    }

    fn apply_art_picker(&mut self, choice: instance_art::Result, window: &Window) {
        let (kind, path, preset) = match choice {
            instance_art::Result::Close => {
                self.close_art_picker();
                return;
            }
            instance_art::Result::Import(kind) => {
                let Some(path) = pick_file(
                    window,
                    match kind {
                        ArtKind::Cover => Pick::Cover,
                        ArtKind::Icon => Pick::Icon,
                    },
                ) else {
                    return;
                };
                if read_image(&path, if kind == ArtKind::Cover { 1280 } else { 192 }).is_none() {
                    self.notice("No se pudo leer la imagen seleccionada.".into(), true);
                    self.close_art_picker();
                    return;
                }
                (kind, path, None)
            }
            instance_art::Result::Select(kind, index) => {
                let current = match kind {
                    ArtKind::Cover => self.draft.cover_preset.as_deref(),
                    ArtKind::Icon => self.draft.icon_preset.as_deref(),
                };
                if current.is_some() && current == kind.name(index) {
                    self.close_art_picker();
                    return;
                }
                let Some((path, preset)) = self.prepare_art_preset(kind, index) else {
                    self.notice("No se pudo preparar la imagen seleccionada.".into(), true);
                    self.close_art_picker();
                    return;
                };
                (kind, path, Some(preset))
            }
        };
        match kind {
            ArtKind::Cover => {
                self.draft.cover = Some(path);
                self.draft.cover_preset = preset;
            }
            ArtKind::Icon => {
                self.draft.icon = Some(path);
                self.draft.icon_preset = preset;
            }
        }
        self.art = None;
        self.close_art_picker();
    }

    pub fn poll(&mut self) -> (bool, Option<(PathBuf, String)>) {
        let mut changed = false;
        let mut saved = None;
        while let Ok(message) = self.rx.try_recv() {
            changed = true;
            match message {
                ResultMessage::Versions(list) => self.versions = list,
                ResultMessage::Java(list) => {
                    self.java = Some(list);
                    self.java_refreshing = false;
                }
                ResultMessage::Majors(vendor, list) => {
                    self.java_majors.insert(vendor, Some(list));
                }
                ResultMessage::Builds(key, list) => {
                    if self.java_builds.contains_key(&key) {
                        self.java_builds.insert(key, Some(list));
                    }
                }
                ResultMessage::Loaders(mc, set) => {
                    self.loader_request = None;
                    if self.loader_versions.len() >= 12 {
                        self.loader_versions.clear();
                    }
                    self.loader_versions.insert(mc, set);
                }
                ResultMessage::Packs(key, list) => {
                    self.packs.running = false;
                    if self.packs.key() == key {
                        match list {
                            Ok(catalog) => self.packs.activate(key, catalog),
                            Err(error) => self.packs.search_error = Some((key, error)),
                        }
                    }
                }
                ResultMessage::PackDetails(key, detail) => {
                    self.packs.detail_running = false;
                    if self.packs.detail_key.as_ref() == Some(&key) {
                        if let Some(current) = self.packs.detail.as_mut() {
                            current.description = detail.description;
                            current.body = detail.body;
                            current.gallery = detail.gallery;
                            current.gallery_thumbnails = detail.gallery_thumbnails;
                        } else {
                            self.packs.detail = Some(detail);
                        }
                    }
                }
                ResultMessage::PackImage(url, image) => {
                    self.packs.gallery.receive(url, image);
                }
                ResultMessage::PackMedia(key, images) => {
                    self.packs.media_running = false;
                    if self.packs.media_key.as_ref() == Some(&key) {
                        self.packs.media_images = images;
                    }
                }
                ResultMessage::Thumbnails(key, images) => {
                    self.packs.thumbnail_running = false;
                    if self.packs.thumbnail_key.as_ref() == Some(&key) {
                        self.packs.thumbnail_images = images;
                    }
                }
                ResultMessage::Progress(message) => self.notice(message, false),
                ResultMessage::ExportProgress(text, pct) => {
                    self.export_progress = pct;
                    self.notice(text, false);
                }
                ResultMessage::ExportDone(res) => {
                    self.busy = false;
                    self.export_progress = None;
                    match res {
                        Ok(msg) => self.notice(msg, false),
                        Err(err) => self.notice(err, true),
                    }
                }
                ResultMessage::Saved(result) => {
                    self.busy = false;
                    match result {
                        Ok(value) => saved = Some(value),
                        Err(e) => self.notice(e, true),
                    }
                }
            }
        }
        (changed, saved)
    }
    fn notice(&mut self, s: String, error: bool) {
        self.error = s;
        self.is_error = error;
    }

    pub fn paint(
        &mut self,
        ctx: &egui::Context,
        ui: &mut Ui,
        window: &Window,
        phase: f32,
        elapsed: Duration,
        reduced_motion: bool,
        backdrop: f32,
        friends: &[String],
        friend_heads: &std::collections::BTreeMap<String, Option<TextureHandle>>,
    ) -> (bool, Rect, Option<Rect>) {
        if self.art.is_none() {
            self.art = Some(Art::new(ctx, &self.draft, self.source.as_ref()));
        }
        let screen = ctx.content_rect();
        let scale = if self.mode == Mode::Export {
            (screen.width() / 610.).min(screen.height() / 518.).min(1.)
        } else {
            (screen.width() / 800.).min(screen.height() / 725.).min(1.)
        }
        .max(0.2);
        let view = screen.size() / scale;
        let (w, h, center_y) = if self.mode == Mode::Export {
            let h = if self.error.is_empty() { 466. } else { 496. };
            (580., h, ((view.y - 148.) / 2.).max(h / 2. + 8.))
        } else {
            let h = (view.y - 259.).clamp(540., 840.);
            (
                (view.x * 0.94).clamp(780., 1280.).min(view.x - 12.),
                h,
                (view.y - 51.) / 2.,
            )
        };
        let base_frame = Rect::from_min_size(pos2((view.x - w) / 2., center_y - h / 2.), vec2(w, h));
        let lower = pos2(6., 6.);
        let upper = pos2((view.x - w - 6.).max(6.), (view.y - h - 6.).max(6.));
        let clamped_min = (base_frame.min + self.drag_offset).clamp(lower, upper);
        self.drag_offset = clamped_min - base_frame.min;
        let frame = Rect::from_min_size(clamped_min, base_frame.size());
        let layer = windows_ui::preferences_layer();
        let transform = egui::emath::TSTransform::from_scaling(scale);
        ctx.set_transform_layer(layer, transform);
        windows_ui::paint_modal_backdrop(ui, window, backdrop, 146.);
        let mut close = false;
        let picker_open = self.art_picker.is_some();
        let lightbox_was_open = self.gallery_lightbox;
        egui::Area::new(layer.id)
            .order(layer.order)
            .fixed_pos(frame.min)
            .constrain(false)
            .movable(false)
            .show(ctx, |ui| {
                let r = Rect::from_min_size(ui.min_rect().min, frame.size());
                ui.set_min_size(frame.size());
                ui.set_clip_rect(r.expand(26.));
                let radius = if self.mode == Mode::Export { 14. } else { 20. };
                let stroke = if self.mode == Mode::Export { 1.6 } else { 1.8 };
                windows_ui::shadow(ui.painter(), r, radius, 24);
                windows_ui::dialog_frame(ui.painter(), r, radius, BG, stroke, phase);
                if self.mode == Mode::Export {
                    close = self.paint_export(ui, r, elapsed, friends, friend_heads);
                } else if picker_open || self.gallery_lightbox {
                    ui.scope_builder(egui::UiBuilder::new().disabled(), |ui| {
                        self.paint_form(ui, r, window, elapsed, reduced_motion);
                    });
                } else {
                    close = self.paint_form(ui, r, window, elapsed, reduced_motion);
                }
            });
        if lightbox_was_open {
            self.paint_gallery_lightbox(ctx, Rect::from_min_size(Pos2::ZERO, view), transform);
        }
        let mut picker_surface = None;
        if picker_open && let Some(picker) = &mut self.art_picker {
            let view = Rect::from_min_size(Pos2::ZERO, view);
            let r = picker.area(view);
            let layer = Self::picker_layer();
            ctx.set_transform_layer(layer, transform);
            let choice = egui::Area::new(layer.id)
                .order(layer.order)
                .fixed_pos(view.min)
                .default_size(view.size())
                .fade_in(false)
                .movable(false)
                .constrain(false)
                .show(ctx, |ui| {
                    ui.set_min_size(view.size());
                    picker.paint(ui, view, r, phase, elapsed, reduced_motion)
                })
                .inner;
            if let Some(choice) = choice {
                self.apply_art_picker(choice, window);
                ctx.request_repaint();
            }
            picker_surface = Some(transform * r);
        }
        (close, transform * frame, picker_surface)
    }

    fn paint_export(
        &mut self,
        ui: &mut Ui,
        r: Rect,
        elapsed: Duration,
        friends: &[String],
        friend_heads: &std::collections::BTreeMap<String, Option<TextureHandle>>,
    ) -> bool {
        let Some(source) = self.source.as_ref() else {
            return true;
        };
        let art = self.art.as_ref().unwrap();
        let p = ui.painter().clone();
        let at = r.min;
        let hdr_drag = ui.interact(
            rect(at, 0., 0., r.width(), 68.),
            ui.id().with("inst-header-drag"),
            Sense::drag(),
        );
        if hdr_drag.dragged() {
            self.drag_offset += hdr_drag.drag_delta();
        }
        let title = |p: &Painter, x, y, s: &str, size, ink| {
            label(p, at + vec2(x, y), Align2::LEFT_CENTER, s, size, true, ink)
        };
        let mut close = close_button(ui, rect(at, 528., 9., 46., 35.));
        neon_pill(
            &p,
            rect(at, 28., 20., 91., 29.),
            C::from_rgb(160, 152, 255),
            "PC A PC",
            Some((art, 0)),
            12.,
            elapsed,
        );
        neon_pill(
            &p,
            rect(at, 131., 20., 109., 29.),
            CYAN,
            "EXPORTAR",
            Some((art, 1)),
            12.,
            elapsed,
        );
        art.symbol(&p, 2, at + vec2(47., 96.), 42., C::WHITE);
        title(&p, 84., 85., "Instancia Seleccionada", 20., WHITE);
        title(
            &p,
            84.,
            110.,
            "Esta instancia será enviada a tu amigo para que la instale.",
            13.5,
            MUTED,
        );
        let card = rect(at, 28., 135., 524., 78.);
        p.rect_filled(card, 14., FIELD);
        image_fill(&p, &art.cover, rect(at, 43., 148., 84., 52.), 9.);
        let info = p.with_clip_rect(card.shrink(10.));
        title(&info, 139., 164., &source.name, 14., WHITE);
        label(
            &info,
            at + vec2(139., 186.),
            Align2::LEFT_CENTER,
            &format!(
                "Minecraft {} · {} · {} mods",
                source.mc_version, source.loader, source.mod_count
            ),
            13.5,
            false,
            MUTED,
        );
        art.symbol(&p, 3, at + vec2(39., 238.), 22., LAVENDER);
        title(&p, 59., 238., "Usuario de destino", 15.5, WHITE);
        let input_r = rect(at, 28., 257., 524., 46.);
        p.rect_filled(input_r, 14., FIELD);
        let text_r = Rect::from_center_size(input_r.center(), vec2(input_r.width() - 28., 22.));
        let response = ui.put(
            text_r,
            egui::TextEdit::singleline(&mut self.recipient)
                .id_salt("recipient")
                .font(FontId::proportional(15.))
                .hint_text("Escribe el usuario de tu amigo...")
                .text_color(WHITE)
                .vertical_align(egui::Align::Center)
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::ZERO)
                .char_limit(24)
                .interactive(!self.busy),
        );
        let banner = rect(at, 28., 319., 524., 67.);
        p.rect_filled(banner, 14., FIELD);
        art.symbol(&p, 4, at + vec2(64., 351.), 34., C::WHITE);
        title(
            &p,
            94.,
            343.,
            "Escribe el nombre de usuario de tu amigo y pulsa",
            13.,
            WHITE,
        );
        title(&p, 399., 343., "Enviar invitación.", 13., LAVENDER);
        label(
            &p,
            at + vec2(94., 365.),
            Align2::LEFT_CENTER,
            "A tu amigo le llegará una notificación para aceptarla e instalarla al instante.",
            12.5,
            false,
            WHITE,
        );
        if !self.error.is_empty() {
            label(
                &p,
                at + vec2(28., 400.),
                Align2::LEFT_CENTER,
                &self.error,
                12.,
                false,
                if self.is_error {
                    C::from_rgb(253, 172, 172)
                } else {
                    C::from_rgb(110, 231, 183)
                },
            );
        }
        if let Some(pct) = self.export_progress {
            let track = rect(at, 28., 416., 524., 6.);
            p.rect_filled(track, 3., C::from_rgba_unmultiplied(255, 255, 255, 22));
            let fill = Rect::from_min_size(track.min, vec2(track.width() * pct.clamp(0.0, 1.0), track.height()));
            p.rect_filled(fill, 3., CYAN);
        }
        let y = r.height() - 60.;
        if button(
            ui,
            rect(at, 387., y, 165., 40.),
            "send",
            if self.busy { "Enviando…" } else { "Enviar invitación" },
            true,
            !self.busy,
        )
        .clicked()
            || (!self.busy && response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
        {
            let name = self.recipient.trim().trim_start_matches('@').to_owned();
            if !crate::minecraft::valid_username(&name) {
                self.notice("Escribe un nombre de usuario válido.".into(), true);
            } else if !crate::minecraft::valid_username(&self.sender) {
                self.notice("Inicia sesión en Perfil antes de enviar una instancia.".into(), true);
            } else {
                let inst = source.clone();
                let sender = self.sender.clone();
                self.busy = true;
                self.export_progress = None;
                self.notice("Empaquetando instancia…".into(), false);
                let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                self.export_cancel = cancel.clone();
                let tx = self.tx.clone();
                let wake = self.wake.clone();
                std::thread::spawn(move || {
                    let tx_p = tx.clone();
                    let wake_p = wake.clone();
                    let res = super::share::send_to_friend(&sender, &name, &inst, &cancel, |msg, pct| {
                        let _ = tx_p.send(ResultMessage::ExportProgress(msg.to_owned(), pct));
                        let _ = wake_p.send_event(());
                    });
                    let _ = tx.send(ResultMessage::ExportDone(res));
                    let _ = wake.send_event(());
                });
            }
        }
        if button(
            ui,
            rect(at, 269., y, 114., 40.),
            "cancel",
            if self.busy { "Detener" } else { "Cancelar" },
            false,
            true,
        )
        .clicked()
        {
            if self.busy {
                self.export_cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                self.notice("Cancelando envío…".into(), false);
            } else {
                close = true;
            }
        }
        if !self.busy {
            let q = self.recipient.trim().trim_start_matches('@').to_ascii_lowercase();
            let mut suggestions: Vec<&String> = Vec::new();
            if !q.is_empty() && !friends.is_empty() {
                let exact = friends.iter().any(|f| f.eq_ignore_ascii_case(&q));
                if !exact {
                    for f in friends {
                        if f.to_ascii_lowercase().starts_with(&q) {
                            suggestions.push(f);
                        }
                    }
                    for f in friends {
                        let fl = f.to_ascii_lowercase();
                        if !fl.starts_with(&q) && fl.contains(&q) {
                            suggestions.push(f);
                        }
                    }
                    suggestions.truncate(4);
                }
            }
            if !suggestions.is_empty() {
                let dd_h = suggestions.len() as f32 * 36. + 8.;
                let dd_r = Rect::from_min_size(
                    pos2(input_r.left(), input_r.bottom() + 6.),
                    vec2(input_r.width(), dd_h),
                );
                let dp = ui.painter().clone();
                dp.rect_filled(dd_r, 12., C::from_rgb(16, 15, 34));
                dp.rect_stroke(
                    dd_r,
                    12.,
                    Stroke::new(1., C::from_rgba_unmultiplied(139, 92, 246, 70)),
                    egui::StrokeKind::Inside,
                );
                for (idx, friend) in suggestions.iter().enumerate() {
                    let row_r = Rect::from_min_size(
                        pos2(dd_r.left() + 4., dd_r.top() + 4. + idx as f32 * 36.),
                        vec2(dd_r.width() - 8., 34.),
                    );
                    let hit = interact(ui, row_r, ("export-friend", idx));
                    if hit.hovered() {
                        dp.rect_filled(row_r, 8., C::from_rgba_unmultiplied(124, 58, 237, 56));
                    }
                    let av_r = Rect::from_min_size(
                        pos2(row_r.left() + 10., row_r.center().y - 11.),
                        vec2(22., 22.),
                    );
                    if let Some(Some(tex)) = friend_heads.get(friend.as_str()) {
                        image_fill(&dp, tex, av_r, 6.);
                    } else {
                        dp.rect_filled(av_r, 6., C::from_rgba_unmultiplied(139, 92, 246, 45));
                    }
                    title(
                        &dp,
                        av_r.right() - at.x + 10.,
                        row_r.center().y - at.y,
                        friend,
                        13.5,
                        WHITE,
                    );
                    if hit.clicked() {
                        self.recipient = (*friend).clone();
                    }
                }
            }
        }
        close && !self.busy
    }

    fn paint_form(
        &mut self, ui: &mut Ui, r: Rect, window: &Window, elapsed: Duration, reduced_motion: bool,
    ) -> bool {
        if !self.custom {
            self.update_pack_catalog(ui.ctx());
            self.sync_pack_name();
            self.prepare_pack_textures(ui.ctx());
        }
        let p = ui.painter().clone();
        let at = r.min;
        let hdr_drag = ui.interact(
            rect(at, 0., 0., r.width(), 68.),
            ui.id().with("inst-header-drag"),
            Sense::drag(),
        );
        if hdr_drag.dragged() {
            self.drag_offset += hdr_drag.drag_delta();
        }
        let edit = self.mode == Mode::Edit;
        let title = if edit { "EDITAR INSTANCIA" } else { "CREAR INSTANCIA" };
        let title_galley = pill_galley(&p, title, 16., CYAN);
        let title_glow = pill_galley(&p, title, 16., C::from_rgba_unmultiplied(6, 243, 232, 6));
        // Legacy `.create-inst-title-pill`: `padding: 0 13px; min-height: 34px; width: fit-content`.
        let pill = rect(at, 26., 18., (title_galley.size().x + 26.).round(), 34.);
        neon_pill_galley(&p, pill, CYAN, &title_galley, Some(&title_glow), None, elapsed);
        if edit {
            let name_x = (pill.right() + 10.) - at.x;
            let header = p.with_clip_rect(rect(at, name_x, 5., (r.width() - name_x - 30.).max(40.), 58.));
            label(
                &header,
                at + vec2(name_x, 35.),
                Align2::LEFT_CENTER,
                &self.original.name,
                20.,
                true,
                WHITE,
            );
        }
        let bottom = r.bottom() - 80.;
        let column = (r.width() - 68.) / 2.;
        let left = rect(at, 24., 78., column, bottom - at.y - 78.);
        let right = Rect::from_min_size(left.min + vec2(column + 20., 0.), left.size());
        let mut pick = None;
        let cover_h = (left.height() * 0.37 - 73.).clamp(62., 144.);
        let cover = rect(left.min, 0., 0., column, cover_h);
        image_fill(&p, &self.art.as_ref().unwrap().cover, cover, 12.);
        p.rect_stroke(
            cover,
            12.,
            Stroke::new(1., C::from_white_alpha(27)),
            StrokeKind::Inside,
        );
        let cover_button = interact(ui, cover, "cover");
        if cover_button.hovered() {
            p.rect_filled(cover, 12., C::from_black_alpha(100));
            self.art
                .as_ref()
                .unwrap()
                .control(&p, 9, cover.center(), 22., WHITE);
        }
        if cover_button.clicked() && !self.busy {
            self.open_art_picker(ArtKind::Cover, reduced_motion);
            ui.ctx().request_repaint();
        }
        let name_at = cover.left_bottom() + vec2(0., 7.);
        let icon = rect(name_at, 8., 4., 50., 50.);
        let icon_click = interact(ui, icon, "icon");
        if icon_click.clicked() && !self.busy {
            self.open_art_picker(ArtKind::Icon, reduced_motion);
            ui.ctx().request_repaint();
        }
        let project_icon = (!self.custom && self.draft.icon.is_none())
            .then(|| {
                self.packs
                    .project()
                    .and_then(|p| self.packs.thumbnails.get(&p.id))
            })
            .flatten();
        let art = self.art.as_ref().unwrap();
        let texture = project_icon.or_else(|| (self.custom || self.draft.icon.is_some()).then_some(&art.icon));
        let hovered = icon_click.hovered() && !self.busy;
        let hover = if reduced_motion { f32::from(hovered) } else {
            ui.ctx().animate_bool_with_time(icon_click.id.with("icon-hover"), hovered, 0.18)
        };
        instance_icon(&p, icon, texture, art, elapsed, hover, reduced_motion);
        label(
            &p,
            name_at + vec2(72., 15.),
            Align2::LEFT_CENTER,
            "Nombre de la instancia",
            12.5,
            true,
            WHITE,
        );
        let name_field = rect(name_at, 72., 27., column - 74., 30.);
        let name_input = input(
            ui,
            name_field,
            "name",
            &mut self.draft.name,
            "Mi instancia",
            13.5,
            50,
            false,
            !self.busy,
        );
        let name_changed = edit && self.original.name != self.draft.name;
        p.hline(
            name_field.x_range(),
            name_field.bottom(),
            if name_changed {
                Stroke::new(1.4, AMBER)
            } else if name_input.has_focus() {
                Stroke::new(2., C::from_rgb(117, 56, 255))
            } else {
                Stroke::new(1., C::from_white_alpha(48))
            },
        );
        if edit {
            diff_chip(
                &p,
                name_field.right_top() - vec2(0., 12.),
                true,
                (column * 0.5).max(68.),
                &self.original.name,
                Some(&self.draft.name),
            );
        }

        let content_y = name_at.y + 68.;
        let mut details_top = content_y;
        if !edit {
            label(
                &p,
                pos2(left.left(), content_y + 8.),
                Align2::LEFT_CENTER,
                "Tipo de instancia",
                12.5,
                true,
                WHITE,
            );
            let option_w = (column - 12.) / 2.;
            let art = self.art.as_ref().unwrap();
            for (i, (name, custom, idx)) in [("Modpack", false, 6), ("Custom", true, 7)]
                .into_iter()
                .enumerate()
            {
                let button = rect(
                    pos2(left.left(), content_y),
                    i as f32 * (option_w + 12.),
                    22.,
                    option_w,
                    50.,
                );
                let active = self.custom == custom;
                let response = interact(ui, button, ("type", i));
                surface(
                    &p,
                    button,
                    12.,
                    if active {
                        C::from_rgb(25, 16, 58)
                    } else {
                        CARD
                    },
                    if active {
                        VIOLET
                    } else if response.hovered() {
                        LINE
                    } else {
                        NONE
                    },
                );
                art.symbol(&p, idx, button.left_center() + vec2(30., 0.), 25., VIOLET);
                label(
                    &p,
                    button.left_center() + vec2(57., 0.),
                    Align2::LEFT_CENTER,
                    name,
                    16.,
                    true,
                    WHITE,
                );
                if response.clicked() && !self.busy && self.custom != custom {
                    if custom {
                        self.pack_name =
                            std::mem::replace(&mut self.draft.name, self.custom_name.clone());
                    } else {
                        self.custom_name =
                            std::mem::replace(&mut self.draft.name, self.pack_name.clone());
                    }
                    self.custom = custom;
                    ui.ctx().request_repaint();
                }
            }
            if self.custom && self.java.is_none() && !self.java_refreshing {
                self.refresh_java();
            }
            details_top += 79.;
        }
        if self.custom {
            self.packs.gallery.pause();
            self.paint_versions(
                ui,
                Rect::from_min_max(pos2(left.left(), details_top), left.max),
                reduced_motion,
            );
            if self.paint_java(ui, right) {
                pick = Some(Pick::Java);
            }
        } else {
            self.paint_modpacks(
                ui,
                rect(
                    pos2(left.left(), details_top),
                    0.,
                    0.,
                    column,
                    (left.bottom() - details_top).max(82.),
                ),
                right,
                !reduced_motion && ui.is_enabled() && !self.busy,
            );
        }

        if let Some(pick) = pick
            && let Some(path) = pick_file(window, pick)
        {
            match pick {
                Pick::Java => {
                    self.draft.java = path.to_string_lossy().into_owned();
                    self.draft.java_runtime = None;
                    self.java_pick_latest = false;
                }
                _ => {}
            }
        }

        let caption = if self.busy && !self.custom {
            "Instalando…"
        } else if self.busy {
            "Guardando…"
        } else if edit {
            "+   Guardar cambios"
        } else if self.custom {
            "+   Crear instancia"
        } else {
            "+   Instalar modpack"
        };
        let save = rect(r.right_bottom(), -207., -52., 183., 36.);
        let cancel = rect(save.left_center(), -110., -18., 98., 36.);
        let changed = self.draft != self.original;
        let click = form_submit(
            ui,
            save,
            caption,
            edit,
            !self.busy
                && if self.custom {
                    (!edit || changed)
                        && (self.draft.loader == "Vanilla"
                            || !self.draft.loader_version.is_empty()
                            || edit
                                && self.original.version == self.draft.version
                                && self.original.loader == self.draft.loader)
                } else {
                    self.packs.search_key.as_ref() == Some(&self.packs.key())
                        && self.packs.project().is_some()
                        && self.packs.release().is_some()
                },
        )
        .clicked();
        let close = button(ui, cancel, "cancel", "Cancelar", false, !self.busy).clicked();

        // Bottom-center IkaBoost toggle + info button (Custom / Edit mode)
        let mut boost_info_anchor: Option<(Rect, Rect, f32)> = None;
        let message_right = if self.custom {
            let label_text = "Activar IkaBoost";
            let label_w = text_width(&p, label_text, 12.5, true);
            let sw_w = 34.;
            let info_d = 20.;
            let pill_w = 12. + sw_w + 9. + label_w + 8. + info_d + 10.;
            let pill_h = 34.;
            let max_x = (cancel.left() - 14. - pill_w).max(r.left() + 24.);
            let pill_x = (r.center().x - pill_w * 0.5).clamp(r.left() + 24., max_x);
            let boost_r = Rect::from_min_size(
                pos2(pill_x, save.center().y - pill_h * 0.5),
                vec2(pill_w, pill_h),
            );
            let supported = self.draft.boost_supported();
            let active = self.draft.boost_active();

            let info_r = Rect::from_center_size(
                pos2(boost_r.right() - 10. - info_d * 0.5, boost_r.center().y),
                vec2(info_d, info_d),
            );
            let toggle_r = Rect::from_min_max(boost_r.min, pos2(info_r.left() - 4., boost_r.bottom()));

            let mut toggle_resp = ui.interact(
                toggle_r,
                ui.id().with("ikaboost-toggle"),
                if supported && !self.busy {
                    Sense::click()
                } else {
                    Sense::hover()
                },
            );
            if !supported {
                toggle_resp = toggle_resp
                    .on_hover_cursor(egui::CursorIcon::NotAllowed)
                    ;
            }
            let info_resp = ui
                .interact(info_r, ui.id().with("ikaboost-info"), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);

            if toggle_resp.clicked() && supported && !self.busy {
                let next = !active;
                self.draft.ika_boost = if edit
                    && next == self.original.boost_active()
                    && self.draft.version == self.original.version
                    && self.draft.loader == self.original.loader
                {
                    self.original.ika_boost
                } else {
                    Some(next)
                };
                ui.ctx().request_repaint();
            }
            if info_resp.clicked() {
                self.boost_info_pinned = !self.boost_info_pinned;
                ui.ctx().request_repaint();
            }

            let active = self.draft.boost_active();

            // Animated pill switch
            let anim = if reduced_motion {
                f32::from(active)
            } else {
                ui.ctx()
                    .animate_bool_with_time(ui.id().with("ikaboost-anim"), active, 0.16)
            };
            let sw_r = Rect::from_center_size(
                pos2(boost_r.left() + 12. + sw_w * 0.5, boost_r.center().y),
                vec2(sw_w, 18.),
            );
            let track_fill = if !supported {
                C::from_rgb(26, 28, 44)
            } else {
                let off = [36., 38., 62.];
                let on = [124., 58., 237.];
                C::from_rgb(
                    (off[0] + (on[0] - off[0]) * anim).round() as u8,
                    (off[1] + (on[1] - off[1]) * anim).round() as u8,
                    (off[2] + (on[2] - off[2]) * anim).round() as u8,
                )
            };
            if supported && active {
                p.rect_filled(sw_r, 9., track_fill);
            } else {
                let track_edge = if !supported {
                    C::from_white_alpha(18)
                } else {
                    C::from_white_alpha(40)
                };
                surface(&p, sw_r, 9., track_fill, track_edge);
            }
            let knob_x = sw_r.left() + 9. + (sw_r.width() - 18.) * anim;
            p.circle_filled(
                pos2(knob_x, sw_r.center().y),
                6.5,
                if !supported {
                    DIM
                } else if active {
                    WHITE
                } else {
                    MUTED
                },
            );

            // Label
            label(
                &p,
                pos2(sw_r.right() + 9., boost_r.center().y),
                Align2::LEFT_CENTER,
                label_text,
                12.5,
                true,
                if !supported {
                    DIM
                } else if active {
                    WHITE
                } else {
                    C::from_rgb(203, 213, 225)
                },
            );

            // Info button ("i")
            let info_hot = info_resp.hovered() || self.boost_info_pinned;
            let info_anim = if reduced_motion {
                f32::from(info_hot)
            } else {
                ui.ctx()
                    .animate_bool_with_time(ui.id().with("ikaboost-info-anim"), info_hot, 0.16)
            };
            let info_radius = info_d * 0.5 + info_anim * 1.0;
            let info_fill = C::from_rgba_unmultiplied(
                (255.0 + (6.0 - 255.0) * info_anim).round() as u8,
                (255.0 + (243.0 - 255.0) * info_anim).round() as u8,
                (255.0 + (232.0 - 255.0) * info_anim).round() as u8,
                (14.0 + (34.0 - 14.0) * info_anim).round() as u8,
            );
            p.circle_filled(info_r.center(), info_radius, info_fill);
            if info_anim > 0.01 {
                p.circle_stroke(
                    info_r.center(),
                    info_radius,
                    Stroke::new(1., CYAN.gamma_multiply(0.85 * info_anim)),
                );
            }
            let info_fg = C::from_rgb(
                (MUTED.r() as f32 + (CYAN.r() as f32 - MUTED.r() as f32) * info_anim).round() as u8,
                (MUTED.g() as f32 + (CYAN.g() as f32 - MUTED.g() as f32) * info_anim).round() as u8,
                (MUTED.b() as f32 + (CYAN.b() as f32 - MUTED.b() as f32) * info_anim).round() as u8,
            );
            label(
                &p,
                info_r.center() + vec2(0., 0.5),
                Align2::CENTER_CENTER,
                "i",
                11.5,
                true,
                info_fg,
            );

            if info_hot || info_anim > 0.01 {
                boost_info_anchor = Some((boost_r, info_r, info_anim));
            }
            boost_r.left() - 12.
        } else {
            cancel.left()
        };

        let message = p.with_clip_rect(Rect::from_min_max(
            pos2(r.left() + 23., bottom),
            pos2(message_right.max(r.left() + 24.), r.bottom()),
        ));
        if !self.error.is_empty() {
            label(
                &message,
                pos2(r.left() + 24., save.center().y),
                Align2::LEFT_CENTER,
                &self.error,
                12.5,
                true,
                if self.is_error {
                    C::from_rgb(253, 172, 172)
                } else {
                    LAVENDER
                },
            );
        } else if edit {
            let changes = [
                (self.draft.name != self.original.name, "Nombre"),
                (self.draft.version != self.original.version, "Minecraft"),
                (
                    (&self.draft.loader, &self.draft.loader_version)
                        != (&self.original.loader, &self.original.loader_version),
                    "Loader",
                ),
                (
                    (self.draft.min_ram, self.draft.max_ram)
                        != (self.original.min_ram, self.original.max_ram),
                    "RAM",
                ),
                (self.draft.jvm != self.original.jvm, "JVM"),
                (
                    self.draft.java != self.original.java
                        || self.draft.java_runtime != self.original.java_runtime,
                    "Java",
                ),
                (self.draft.ika_boost != self.original.ika_boost, "IkaBoost"),
                (self.draft.cover.is_some(), "Portada"),
                (self.draft.icon.is_some(), "Icono"),
            ]
            .into_iter()
            .filter_map(|(changed, label)| changed.then_some(label))
            .collect::<Vec<_>>();
            let at = pos2(r.left() + 24., save.center().y);
            if changes.is_empty() {
                label(
                    &message,
                    at,
                    Align2::LEFT_CENTER,
                    "Sin cambios todavía: lo que elijas distinto aparecerá aquí.",
                    12.5,
                    true,
                    DIM,
                );
            } else {
                let count = format!(
                    "{} {}",
                    changes.len(),
                    if changes.len() == 1 {
                        "cambio"
                    } else {
                        "cambios"
                    }
                );
                label(&message, at, Align2::LEFT_CENTER, &count, 12.5, true, AMBER);
                let mut x = at.x + text_width(&message, &count, 12.5, true) + 9.;
                for change in changes {
                    let w = text_width(&message, change, 12., true) + 18.;
                    let tag = rect(pos2(x, at.y), 0., -11., w, 22.);
                    message.rect_filled(tag, 11., C::from_rgb(40, 31, 31));
                    label(
                        &message,
                        tag.center(),
                        Align2::CENTER_CENTER,
                        change,
                        12.,
                        true,
                        C::from_rgb(253, 230, 138),
                    );
                    x += w + 6.;
                }
                if let Some(source) = &self.source
                    && source.mod_count > 0
                    && (self.original.version != self.draft.version
                        || self.original.loader != self.draft.loader
                        || self.original.loader_version != self.draft.loader_version)
                {
                    let full = format!(
                        "Tienes {} mods: revisa que sean compatibles",
                        source.mod_count
                    );
                    let short = format!("Tienes {} mods: revisa compatibilidad", source.mod_count);
                    let compact = format!("{} mods", source.mod_count);
                    let avail = message_right - (x + 4.);
                    let warn = if text_width(&message, &full, 12., true) <= avail {
                        full
                    } else if text_width(&message, &short, 12., true) <= avail {
                        short
                    } else {
                        compact
                    };
                    label(
                        &message,
                        pos2(x + 4., at.y),
                        Align2::LEFT_CENTER,
                        &warn,
                        12.,
                        true,
                        C::from_rgb(252, 165, 165),
                    );
                }
            }
        }
        if click {
            if self.mode == Mode::Create
                && self.draft.cover.is_none()
                && let Some(index) = ArtKind::Cover.index(CREATE_COVER)
                && let Some((path, preset)) = self.prepare_art_preset(ArtKind::Cover, index)
            {
                self.draft.cover = Some(path);
                self.draft.cover_preset = Some(preset);
            }
            if self.custom {
                let draft = self.draft.clone();
                let original = self.original.clone();
                let source = self.source.clone().filter(|_| edit);
                self.busy = true;
                self.error.clear();
                let art_files = self.art_files.clone();
                self.background(move || {
                    let _art_files = art_files;
                    let saved = instances::save(&draft, source.as_ref().map(|s| (s, &original)))
                        .map(|path| {
                            (
                                path,
                                format!(
                                    "{}: {}",
                                    if edit {
                                        "Instancia editada"
                                    } else {
                                        "Instancia creada"
                                    },
                                    draft.name
                                ),
                            )
                        });
                    ResultMessage::Saved(saved)
                });
            } else if let (Some(project), Some(release)) =
                (self.packs.project(), self.packs.release())
            {
                let project = project.clone();
                let release = release.clone();
                let mut draft = self.draft.clone();
                draft.java.clear();
                draft.java_runtime = None;
                if draft.name == "Mi instancia" {
                    draft.name = project
                        .title
                        .chars()
                        .filter(|c| !c.is_control())
                        .take(50)
                        .collect();
                }
                self.busy = true;
                self.notice("Preparando instalación…".into(), false);
                let tx = self.tx.clone();
                let wake = self.wake.clone();
                let art_files = self.art_files.clone();
                self.background(move || {
                    let _art_files = art_files;
                    let result = instances::install_pack(&draft, &project, &release, |message| {
                        if tx.send(ResultMessage::Progress(message)).is_ok() {
                            let _ = wake.send_event(());
                        }
                    });
                    ResultMessage::Saved(
                        result.map(|path| (path, format!("Modpack instalado: {}", draft.name))),
                    )
                });
            }
        }
        if let Some((boost_r, info_r, pop_anim)) = boost_info_anchor {
            let pop = paint_boost_info(ui, r, boost_r, info_r, &self.draft, pop_anim);
            if self.boost_info_pinned
                && ui.input(|i| {
                    i.key_pressed(egui::Key::Escape)
                        || (i.pointer.primary_clicked()
                            && i.pointer
                                .interact_pos()
                                .is_some_and(|pos| !pop.contains(pos) && !info_r.contains(pos)))
                })
            {
                self.boost_info_pinned = false;
                ui.ctx().request_repaint();
            }
        }
        close
    }

    fn update_pack_catalog(&mut self, ctx: &egui::Context) {
        let key = self.packs.key();
        let failed = self
            .packs
            .search_error
            .as_ref()
            .is_some_and(|(failed, _)| failed == &key);
        let default = key.query.is_empty() && key.minecraft.is_empty();
        if (self.packs.search_after.is_some()
            || self.packs.search_key.as_ref() != Some(&key) && !failed)
            && (!self.packs.running || default)
        {
            let remaining = self.packs.search_after.map_or(Duration::ZERO, |when| {
                when.saturating_duration_since(Instant::now())
            });
            if remaining.is_zero() {
                self.query_packs();
            } else {
                ctx.request_repaint_after(remaining);
            }
        }
        if let Some((page, index)) = self.packs.next_selection.take() {
            self.packs.page = page;
            self.select_pack(index);
        }
    }

    fn query_packs(&mut self) {
        let key = self.packs.key();
        if key.query.is_empty() && key.minecraft.is_empty() {
            self.open_pack_catalog();
            return;
        }
        self.packs.search_error = None;
        self.packs.running = true;
        self.packs.search_after = None;
        self.background(move || {
            let results = modpack_catalog::search(key.provider, &key.query, &key.minecraft);
            ResultMessage::Packs(key, results)
        });
    }

    fn open_pack_catalog(&mut self) {
        let key = self.packs.key();
        let provider = key.provider;
        self.packs.activate(key, modpack_catalog::open(provider));
        self.packs.search_after = None;
        std::thread::spawn(move || modpack_catalog::refresh_next_open(provider));
    }

    fn sync_pack_name(&mut self) {
        if let Some(project) = self.packs.project() {
            let title: String = project
                .title
                .chars()
                .filter(|c| !c.is_control())
                .take(50)
                .collect();
            if self.draft.name == self.packs.automatic_name {
                self.draft.name.clone_from(&title);
            }
            self.packs.automatic_name = title;
        }
    }

    fn select_pack(&mut self, index: usize) {
        self.packs.selected = index;
        self.packs.reset_detail();
        if index == 0
            && let Some(catalog) = &self.packs.catalog
            && let Some(details) = catalog.first_details()
            && let Some(project) = catalog.projects.first()
            && let Some(key) = &self.packs.search_key
        {
            self.packs.detail = Some(details);
            if self
                .packs
                .detail
                .as_ref()
                .is_some_and(|detail| !detail.body.is_empty())
            {
                self.packs.detail_key = Some(pack_detail_key(project, &key.minecraft));
            }
        }
    }

    fn prepare_pack_textures(&mut self, ctx: &egui::Context) {
        let Some(key) = self
            .packs
            .search_key
            .clone()
            .map(|key| (key, self.packs.page))
        else {
            return;
        };
        if self.packs.thumbnail_key.as_ref() != Some(&key) {
            if self.packs.thumbnail_key.is_none() {
                self.packs.snapshot_hero = self
                    .packs
                    .catalog
                    .as_ref()
                    .and_then(Catalog::first_hero)
                    .map(|(url, image)| {
                        (
                            url,
                            load_image(
                                ctx,
                                "modpack-featured",
                                &image,
                                egui::TextureOptions::LINEAR,
                            ),
                        )
                    });
            }
            self.packs.thumbnail_key = Some(key);
            self.packs.thumbnails.clear();
            self.packs.thumbnail_attempted = false;
            self.packs.thumbnail_images = self
                .packs
                .catalog
                .as_ref()
                .map(|catalog| catalog.page_images(self.packs.page))
                .unwrap_or_default();
        }
        for (id, image) in self.packs.thumbnail_images.drain(..) {
            let texture = load_image(
                ctx,
                "modpack-thumbnail",
                &image,
                egui::TextureOptions::LINEAR,
            );
            self.packs.thumbnails.insert(id, texture);
        }
    }

    fn paint_modpacks(&mut self, ui: &mut Ui, left: Rect, right: Rect, animate_gallery: bool) {
        let p = ui.painter().clone();
        let at = left.min;
        let w = left.width();
        let filter_w = (w * 0.14).clamp(67., 85.);
        let curse_w = (w * 0.177).clamp(83., 107.);
        let modrinth_w = (w * 0.15).clamp(77., 91.);
        let search_w = w - filter_w - curse_w - modrinth_w - 21.;
        label(
            &p,
            at + vec2(0., 6.),
            Align2::LEFT_CENTER,
            "Buscar modpack",
            12.5,
            true,
            WHITE,
        );
        let field = rect(at, 0., 21., search_w, 30.);
        surface(&p, field, 10., FIELD, LINE);
        magnifier(&p, field.left_center() + vec2(18., 0.));
        let search = input(
            ui,
            Rect::from_min_max(field.min + vec2(33., 0.), field.max - vec2(8., 0.)),
            "modpack-query",
            &mut self.packs.query,
            "",
            12.,
            100,
            false,
            !self.busy,
        );
        if search.changed() {
            self.packs.search_after = Some(Instant::now() + Duration::from_millis(350));
            ui.ctx().request_repaint_after(Duration::from_millis(350));
        }
        if search.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            self.packs.search_after = Some(Instant::now());
            ui.ctx().request_repaint();
        }
        let filter = if self.packs.filter.is_empty() {
            "Todas"
        } else {
            &self.packs.filter
        };
        let filter_button = rect(at, search_w + 8., 21., filter_w, 30.);
        surface(&p, filter_button, 8., CARD, C::from_white_alpha(27));
        if small_button(
            ui,
            filter_button,
            "pack-filter",
            filter,
            self.packs.filter_open,
        )
        .clicked()
            && !self.busy
        {
            self.packs.filter_open = !self.packs.filter_open;
        }
        chevron(
            &p,
            filter_button.right_center() - vec2(10., 0.),
            self.packs.filter_open,
        );
        self.art.as_ref().unwrap().symbol(
            &p,
            9,
            filter_button.left_center() + vec2(15., 0.),
            13.,
            MUTED,
        );
        for (i, provider) in [Provider::CurseForge, Provider::Modrinth]
            .into_iter()
            .enumerate()
        {
            let button = rect(
                at,
                search_w + filter_w + 15. + if i == 0 { 0. } else { curse_w + 6. },
                21.,
                if i == 0 { curse_w } else { modrinth_w },
                30.,
            );
            let active = self.packs.provider == provider;
            let response = interact(ui, button, ("provider", i));
            surface(
                &p,
                button,
                8.,
                if active {
                    C::from_rgb(32, 23, 59)
                } else {
                    CARD
                },
                if active {
                    C::from_rgb(168, 85, 247)
                } else {
                    C::from_white_alpha(28)
                },
            );
            p.image(
                self.art.as_ref().unwrap().platforms[i].id(),
                Rect::from_center_size(button.left_center() + vec2(16., 0.), vec2(15., 15.)),
                UV,
                WHITE,
            );
            label(
                &p.with_clip_rect(button),
                button.left_center() + vec2(29., 0.),
                Align2::LEFT_CENTER,
                provider.label(),
                11.,
                true,
                if active { WHITE } else { MUTED },
            );
            if response.clicked() && !self.busy && !active {
                self.packs.provider = provider;
                self.packs.filter_open = false;
                self.packs.search_after = Some(Instant::now());
                ui.ctx().request_repaint();
            }
        }

        let key = self.packs.key();
        let compact_grid = left.height() < 180.;
        let panel = Rect::from_min_max(
            at + vec2(1., if compact_grid { 78. } else { 93. }),
            left.max - vec2(1., 1.),
        );
        let list = self.packs.projects();
        let pages = list.len().div_ceil(PAGE_SIZE);
        label(
            &p,
            at + vec2(0., if compact_grid { 63. } else { 74. }),
            Align2::LEFT_CENTER,
            if self.packs.filter_open {
                "Versión de Minecraft"
            } else {
                "Resultados"
            },
            12.5,
            true,
            WHITE,
        );
        if !self.packs.filter_open && !list.is_empty() {
            let count = format!("{} modpacks", list.len());
            tag(
                &p,
                at + vec2(69., if compact_grid { 53. } else { 64. }),
                &count,
                10.,
            );
        }
        if !self.packs.filter_open && pages > 1 {
            let page = self.packs.page;
            let tab_width = 27.;
            let width = tab_width * pages as f32 + 48.;
            let tabs = rect(
                left.right_top(),
                -width,
                if compact_grid { 51. } else { 59. },
                width,
                28.,
            );
            surface(&p, tabs, 8., FIELD, LINE);
            for i in 0..pages + 2 {
                let offset = match i {
                    0 => 2.,
                    i if i == pages + 1 => width - 25.,
                    i => 24. + tab_width * (i - 1) as f32,
                };
                let tab = rect(tabs.min, offset, 4., 23., 20.);
                let (go, caption) = match i {
                    0 => (page.checked_sub(1), "‹".to_owned()),
                    i if i == pages + 1 => ((page + 1 < pages).then_some(page + 1), "›".to_owned()),
                    i => (Some(i - 1), i.to_string()),
                };
                let active = i == page + 1;
                let response = interact(ui, tab, ("pack-page", i));
                if active || (go.is_some() && response.hovered()) {
                    surface(
                        &p,
                        tab,
                        5.,
                        C::from_rgb(37, 22, 70),
                        if active {
                            C::from_rgb(168, 85, 247)
                        } else {
                            LINE
                        },
                    );
                }
                label(
                    &p,
                    tab.center(),
                    Align2::CENTER_CENTER,
                    &caption,
                    11.,
                    true,
                    if active {
                        WHITE
                    } else if go.is_some() {
                        MUTED
                    } else {
                        DIM.gamma_multiply(0.45)
                    },
                );
                if response.clicked()
                    && !self.busy
                    && let Some(go) = go.filter(|p| *p != page)
                {
                    self.packs.next_selection = Some((go, go * PAGE_SIZE));
                    ui.ctx().request_repaint();
                }
            }
        }

        if self.packs.filter_open {
            let mut version = None;
            rows(ui, panel, "pack-mc-versions", |ui| {
                for mc in std::iter::once("").chain(self.versions.iter().map(String::as_str)) {
                    if list_row(
                        ui,
                        panel.width(),
                        27.,
                        ("pack-mc", mc),
                        if mc.is_empty() {
                            "Todas las versiones"
                        } else {
                            mc
                        },
                        "",
                        mc == self.packs.filter,
                    )
                    .clicked()
                        && !self.busy
                    {
                        version = Some(mc.to_owned());
                    }
                }
            });
            if let Some(v) = version {
                self.packs.filter_open = false;
                if self.packs.filter != v {
                    self.packs.filter = v;
                    self.packs.search_after = Some(Instant::now());
                    ui.ctx().request_repaint();
                }
            }
        } else {
            let mut selected = None;
            if !self.packs.projects().is_empty() {
                selected = self.paint_pack_grid(ui, panel);
            } else if self.packs.search_key.as_ref() != Some(&key)
                || self.packs.running
                || self.packs.search_after.is_some()
            {
                center_notice(ui, panel, "Buscando modpacks…");
            } else {
                center_notice(ui, panel, "No se encontraron modpacks.");
            }
            if let Some(i) = selected
                && self.packs.selected != i
            {
                self.packs.next_selection = Some((self.packs.page, i));
                ui.ctx().request_repaint();
            }
        }
        if !self.packs.filter_open && self.packs.search_key.as_ref() != Some(&self.packs.key()) {
            let status = rect(
                at,
                155.,
                if compact_grid { 53. } else { 64. },
                (w - 325.).max(62.),
                21.,
            );
            if let Some((_, _error)) = self
                .packs
                .search_error
                .as_ref()
                .filter(|(failed, _)| failed == &key)
            {
                if small_button(ui, status, "retry-packs", "Reintentar", false)
                    
                    .clicked()
                {
                    self.query_packs();
                }
            } else {
                center_notice(ui, status, "Buscando…");
            }
        }

        let Some(project) = self.packs.project().cloned() else {
            surface(
                &p,
                right,
                14.,
                C::from_rgb(10, 10, 29),
                C::from_rgb(42, 26, 73),
            );
            let center = right.center();
            p.rect_filled(
                Rect::from_center_size(center - vec2(0., 44.), vec2(68., 68.)),
                16.,
                C::from_rgb(24, 18, 50),
            );
            self.art
                .as_ref()
                .unwrap()
                .symbol(&p, 8, center - vec2(0., 44.), 44., WHITE);
            label(
                &p,
                center + vec2(0., 10.),
                Align2::CENTER_CENTER,
                "Selecciona un modpack",
                15.,
                true,
                WHITE,
            );
            return;
        };
        let mc = self
            .packs
            .search_key
            .as_ref()
            .map(|key| key.minecraft.as_str())
            .unwrap_or_default();
        let detail_key = pack_detail_key(&project, mc);
        if self.packs.detail_key.as_ref() != Some(&detail_key) && !self.packs.detail_running {
            self.packs.detail_key = Some(detail_key.clone());
            self.packs.detail_running = true;
            let (project, mc) = (project.clone(), mc.to_owned());
            self.background(move || {
                ResultMessage::PackDetails(detail_key, modpacks::details(&project, &mc))
            });
        }
        self.paint_pack_details(ui, right, &project, animate_gallery);
    }

    fn paint_pack_grid(&mut self, ui: &mut Ui, panel: Rect) -> Option<usize> {
        self.prepare_pack_textures(ui.ctx());
        let page = self.packs.page;
        let start = page * PAGE_SIZE;
        if !self.packs.thumbnail_running
            && !self.packs.thumbnail_attempted
            && let Some(key) = self.packs.thumbnail_key.clone()
            && let Some(catalog) = self.packs.catalog.as_ref()
        {
            self.packs.thumbnail_attempted = true;
            let entries = catalog
                .page(page)
                .iter()
                .filter(|project| !self.packs.thumbnails.contains_key(&project.id))
                .map(|project| (project.id.clone(), project.icon.clone()))
                .collect::<Vec<_>>();
            if !entries.is_empty() {
                self.packs.thumbnail_running = true;
                self.background(move || {
                    ResultMessage::Thumbnails(key, modpacks::thumbnails(&entries))
                });
            }
        }

        let gap = 7.;
        let cell_w = (panel.width() - gap * 4.) / 5.;
        let cell_h = (panel.height() - gap * 2.) / 3.;
        let p = ui.painter().with_clip_rect(panel);
        let tiles = &self.packs.thumbnails;
        let mut selected = None;
        for (offset, project) in self
            .packs
            .projects()
            .iter()
            .skip(start)
            .take(PAGE_SIZE)
            .enumerate()
        {
            let i = start + offset;
            let cell = rect(
                panel.min,
                (offset % 5) as f32 * (cell_w + gap),
                (offset / 5) as f32 * (cell_h + gap),
                cell_w,
                cell_h,
            );
            let response = interact(ui, cell, ("pack-card", i));
            let active = self.packs.selected == i;
            response.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::WidgetType::SelectableLabel,
                    !self.busy,
                    active,
                    &project.title,
                )
            });
            let hover = response.hovered();
            surface(
                &p,
                cell,
                9.,
                if active {
                    C::from_rgb(28, 17, 55)
                } else if hover {
                    C::from_rgb(25, 18, 46)
                } else {
                    CARD
                },
                if active {
                    C::from_rgb(168, 85, 247)
                } else if hover {
                    LINE
                } else {
                    C::from_white_alpha(19)
                },
            );
            let small = cell_h < 49.;
            let thumb = if small {
                Rect::from_min_size(
                    cell.min + vec2(5., 5.),
                    vec2((cell_h - 10.).min(24.), cell_h - 10.),
                )
            } else {
                Rect::from_min_max(cell.min + vec2(6., 6.), cell.max - vec2(6., 25.))
            };
            let texture = tiles.get(&project.id);
            if let Some(texture) = texture.filter(|_| thumb.height() > 2.) {
                image_fill(&p, texture, thumb, 6.);
            }
            let at = if texture.is_none() {
                cell.left_center() + vec2(7., 0.)
            } else if small {
                pos2(thumb.right() + 4., cell.center().y)
            } else {
                pos2(cell.left() + 7., cell.bottom() - 11.)
            };
            let title_room = cell.right() - at.x - 6.;
            let title = ellipsize(&p, &project.title, 11., true, title_room);
            label(
                &p.with_clip_rect(cell.shrink(4.)),
                at,
                Align2::LEFT_CENTER,
                &title,
                11.,
                true,
                WHITE,
            );
            if response
                
                .clicked()
                && !self.busy
            {
                selected = Some(i);
            }
        }
        selected
    }

    fn paint_pack_details(
        &mut self,
        ui: &mut Ui,
        right: Rect,
        project: &Project,
        animate_gallery: bool,
    ) {
        let p = ui.painter().with_clip_rect(right);
        let width = right.width();
        let tight = right.height() < 460.;
        let gap = if tight { 7. } else { 10. };
        let line = C::from_white_alpha(20);
        let cover_height = (right.height() * if tight { 0.30 } else { 0.34 }).clamp(80., 190.);
        let featured = (self.packs.selected == 0)
            .then_some(self.packs.snapshot_hero.as_ref())
            .flatten();
        let shots: Vec<_> = self
            .packs
            .detail
            .as_ref()
            .map(|d| d.gallery.as_slice())
            .unwrap_or(&project.gallery)
            .iter()
            .filter(|url| **url != project.icon)
            .cloned()
            .collect();
        let count = shots.len().max(1);
        if let Some(detail) = self.packs.detail.as_ref()
            && let Some(key) = self.packs.detail_key.as_ref()
            && !self.packs.detail_running
            && !self.packs.media_running
            && self.packs.media_key.as_ref() != Some(key)
        {
            let key = key.clone();
            let entries = detail
                .body
                .iter()
                .filter_map(|block| match block {
                    DescriptionBlock::Image { url, .. } => Some((url.clone(), url.clone(), 560)),
                    _ => None,
                })
                .take(8)
                .chain(shots.iter().map(|url| {
                    (
                        url.clone(),
                        detail.gallery_thumbnails.get(url).unwrap_or(url).clone(),
                        116,
                    )
                }))
                .collect::<Vec<_>>();
            self.packs.media_key = Some(key.clone());
            if !entries.is_empty() {
                self.packs.media_running = true;
                self.background(move || {
                    ResultMessage::PackMedia(key, modpacks::detail_images(&entries))
                });
            }
        }
        for (key, image) in self.packs.media_images.drain(..) {
            let texture = load_image(
                ui.ctx(),
                "modpack-media",
                &image,
                egui::TextureOptions::LINEAR,
            );
            self.packs.media_textures.insert(key, texture);
        }

        let frame = self.packs.gallery.frame(
            ui.ctx(),
            &shots,
            featured,
            &self.packs.media_textures,
            animate_gallery,
        );
        if let Some(url) = frame.request {
            self.packs.lightbox_requested.insert(url.clone());
            self.background(move || {
                let image = modpacks::artwork(&url, 1920);
                ResultMessage::PackImage(url, image)
            });
        }
        let missing: Vec<String> = shots
            .iter()
            .filter(|url| {
                self.packs.gallery.cached_full(url).is_none()
                    && self.packs.lightbox_requested.insert((*url).clone())
            })
            .cloned()
            .collect();
        if !missing.is_empty() {
            let tx = self.tx.clone();
            let wake = self.wake.clone();
            std::thread::spawn(move || {
                std::thread::scope(|s| {
                    for url in missing {
                        let tx = tx.clone();
                        let wake = wake.clone();
                        s.spawn(move || {
                            let image = modpacks::artwork(&url, 1920);
                            if tx.send(ResultMessage::PackImage(url, image)).is_ok() {
                                let _ = wake.send_event(());
                            }
                        });
                    }
                });
            });
        }
        let artwork = self.packs.thumbnails.get(&project.id);
        let gallery_h = cover_height
            + if count > 1 {
                if tight { 38. } else { 48. }
            } else {
                13.
            };
        let gallery = rect(right.min, 0., 0., width - 2., gallery_h);
        let hero = rect(right.min, 0., 0., gallery.width(), cover_height);
        surface(&p, gallery, 14., CARD, line);
        if let Some(texture) = frame
            .texture
            .as_ref()
            .or_else(|| featured.map(|(_, texture)| texture))
            .or(artwork)
        {
            if let Some((previous, direction, t)) = &frame.transition {
                gallery_image(
                    &p,
                    previous,
                    hero,
                    -direction * 0.28 * *t,
                    [0., 0.],
                    1.02 + 0.04 * *t,
                    1. - *t,
                );
                gallery_image(
                    &p,
                    texture,
                    hero,
                    direction * 0.28 * (1. - *t),
                    [0., 0.],
                    frame.zoom + 0.06 * (1. - *t),
                    *t,
                );
            } else {
                gallery_image(&p, texture, hero, 0., frame.pan, frame.zoom, 1.);
            }
        }
        let hero_hit = ui
            .interact(hero, ui.id().with("pack-gallery-zoom"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::ZoomIn);
        if hero_hit.clicked() {
            self.gallery_lightbox = true;
            ui.ctx().request_repaint();
        }
        let shot_text = format!("Captura {}/{count}", frame.index + 1);
        let shot_badge = rect(hero.right_bottom(), -86., -27., 76., 22.);
        surface(
            &p,
            shot_badge,
            6.,
            C::from_black_alpha(200),
            C::from_white_alpha(48),
        );
        label(
            &p,
            shot_badge.center(),
            Align2::CENTER_CENTER,
            &shot_text,
            10.5,
            true,
            WHITE,
        );
        if let Some(progress) = frame.progress {
            let track = rect(hero.left_bottom(), 0., -2.5, hero.width(), 2.5);
            p.rect_filled(track, 0., C::from_white_alpha(23));
            if progress > 0. {
                let fill = rect(track.min, 0., 0., track.width() * progress, track.height());
                horizontal_gradient(
                    &p,
                    fill,
                    C::from_rgb(124, 58, 237),
                    C::from_rgb(192, 132, 252),
                );
            }
        }
        if count > 1 {
            let strip = Rect::from_min_max(
                hero.left_bottom() + vec2(9., 6.),
                gallery.right_bottom() - vec2(5., 5.),
            );
            let mut pick = None;
            ui.scope_builder(egui::UiBuilder::new().max_rect(strip), |ui| {
                ui.set_clip_rect(strip);
                ui.style_mut().always_scroll_the_only_direction = true;
                egui::ScrollArea::horizontal()
                    .id_salt(("pack-gallery", &project.id))
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 6.;
                        ui.horizontal(|ui| {
                            for (i, url) in shots.iter().enumerate() {
                                let (tile, button) = ui.allocate_exact_size(
                                    vec2(54., (strip.height() - 2.).min(35.)),
                                    Sense::click(),
                                );
                                let selected = frame.index == i;
                                if selected && frame.changed {
                                    button.scroll_to_me(Some(egui::Align::Center));
                                }
                                let painter = ui.painter();
                                let texture = self
                                    .packs
                                    .media_textures
                                    .get(url)
                                    .or_else(|| {
                                        featured
                                            .filter(|(ready, _)| ready == url)
                                            .map(|(_, texture)| texture)
                                    })
                                    .or_else(|| {
                                        selected.then_some(frame.texture.as_ref()).flatten()
                                    });
                                painter.rect_filled(tile, 5., FIELD);
                                if let Some(texture) = texture {
                                    image_fill(painter, texture, tile, 5.);
                                }
                                if !selected && !button.hovered() {
                                    painter.rect_filled(tile, 5., C::from_black_alpha(82));
                                }
                                painter.rect_stroke(
                                    tile,
                                    5.,
                                    Stroke::new(
                                        1.,
                                        if selected {
                                            C::from_rgb(177, 101, 255)
                                        } else {
                                            line
                                        },
                                    ),
                                    StrokeKind::Inside,
                                );
                                if button
                                    
                                    .clicked()
                                {
                                    pick = Some(i);
                                }
                            }
                        });
                    });
            });
            if let Some(i) = pick {
                self.packs.gallery.pick(i);
                ui.ctx().request_repaint();
            }
        }

        let meta_h = if tight { 53. } else { 66. };
        let meta = rect(gallery.left_bottom(), 0., gap, gallery.width(), meta_h);
        surface(&p, meta, 13., CARD, line);
        let pic = Rect::from_center_size(meta.left_center() + vec2(36., 0.), vec2(42., 42.));
        if let Some(texture) = artwork {
            image_fill(&p, texture, pic, 9.);
            p.rect_stroke(pic, 9., Stroke::new(1., VIOLET), StrokeKind::Inside);
        }
        let title_pos = meta.left_center() + vec2(70., -8.);
        let site = rect(meta.right_center(), -133., -14., 118., 27.);
        let title_clip =
            Rect::from_min_max(title_pos - vec2(1., 19.), site.left_bottom() - vec2(7., 0.));
        let provider = project.provider.label();
        let platform_w = if project.provider == Provider::CurseForge {
            74.
        } else {
            65.
        };
        let available = (title_clip.right() - title_pos.x - platform_w - 10.).max(30.);
        let title = ellipsize(&p, &project.title, 15., true, available);
        let title_w = text_width(&p, &title, 15., true);
        label(
            &p.with_clip_rect(title_clip),
            title_pos,
            Align2::LEFT_CENTER,
            &title,
            15.,
            true,
            WHITE,
        );
        let stamp = rect(title_pos, title_w + 8., -9., platform_w, 18.);
        let platform_color = if project.provider == Provider::CurseForge {
            C::from_rgb(249, 133, 49)
        } else {
            C::from_rgb(65, 214, 128)
        };
        surface(
            &p,
            stamp,
            9.,
            platform_color.gamma_multiply(0.10),
            platform_color.gamma_multiply(0.52),
        );
        label(
            &p,
            stamp.center(),
            Align2::CENTER_CENTER,
            provider,
            10.5,
            true,
            platform_color,
        );
        label(
            &p.with_clip_rect(meta),
            title_pos + vec2(0., 19.),
            Align2::LEFT_CENTER,
            &format!(
                "Por {}  ·  {} descargas",
                project.author,
                compact_count(project.downloads)
            ),
            11.,
            false,
            MUTED,
        );
        let site_click = interact(ui, site, "pack-web");
        surface(
            &p,
            site,
            8.,
            C::from_white_alpha(10),
            if site_click.hovered() {
                LINE
            } else {
                C::from_white_alpha(30)
            },
        );
        self.art
            .as_ref()
            .unwrap()
            .control(&p, 8, site.left_center() + vec2(18., 0.), 12., MUTED);
        label(
            &p,
            site.left_center() + vec2(31., 0.),
            Align2::LEFT_CENTER,
            "Página oficial",
            11.5,
            true,
            MUTED,
        );
        if site_click.clicked() {
            open_pack_url(&project.web_url);
        }

        let version_h = if tight { 61. } else { 74. };
        let version_card = rect(
            right.left_bottom(),
            0.,
            -version_h,
            gallery.width(),
            version_h,
        );
        let desc_card = Rect::from_min_max(
            meta.left_bottom() + vec2(0., gap),
            version_card.right_top() - vec2(0., gap),
        );
        surface(&p, version_card, 13., CARD, line);
        if desc_card.height() > 20. {
            surface(&p, desc_card, 13., CARD, line);
            label(
                &p.with_clip_rect(desc_card),
                desc_card.min + vec2(14., 19.),
                Align2::LEFT_CENTER,
                if self.packs.release_open {
                    "VERSIONES DEL MODPACK"
                } else {
                    "DESCRIPCIÓN OFICIAL"
                },
                11.5,
                true,
                LAVENDER,
            );
        }
        let content = Rect::from_min_max(
            desc_card.min + vec2(14., 38.),
            desc_card.max - vec2(12., 8.),
        );
        let mut picked = None;
        if self.packs.release_open {
            if let Some(Ok(versions)) = self.packs.detail.as_ref().map(|d| &d.versions) {
                rows(ui, content, ("pack-releases", &project.id), |ui| {
                    for (i, version) in versions.iter().enumerate() {
                        if list_row(
                            ui,
                            content.width(),
                            32.,
                            ("pack-release", i),
                            &version.title,
                            &format!("Minecraft {} · {}", version.minecraft, version.loader),
                            i == self.packs.release,
                        )
                        
                        .clicked()
                            && !self.busy
                        {
                            picked = Some(i);
                        }
                    }
                });
            }
        } else {
            let detail = self.packs.detail.as_ref();
            rows(ui, content, ("pack-description", &project.id), |ui| {
                ui.set_width(content.width() - 5.);
                if let Some(detail) = detail.filter(|d| !d.body.is_empty()) {
                    paint_pack_description(ui, &detail.body, &self.packs.media_textures);
                } else {
                    ui.label(
                        egui::RichText::new(
                            detail.map_or(&project.description, |d| &d.description),
                        )
                        .size(13.)
                        .color(C::from_rgb(209, 216, 229)),
                    );
                }
            });
        }
        if let Some(i) = picked {
            self.packs.release = i;
            self.packs.release_open = false;
        }
        label(
            &p,
            version_card.min + vec2(14., if tight { 14. } else { 18. }),
            Align2::LEFT_CENTER,
            "Versión específica del modpack:",
            11.5,
            true,
            WHITE,
        );
        let mut footer = rect(
            version_card.left_bottom(),
            14.,
            if tight { -36. } else { -44. },
            version_card.width() - 29.,
            if tight { 27. } else { 34. },
        );
        let mut retry = false;
        if let Some(release) = self.packs.release() {
            let minecraft = format!("Minecraft {}", release.minecraft);
            let loader = release.loader.clone();
            let title = format!("{} • {} ({})", release.title, minecraft, loader);
            let reserve = if width > 460. { 174. } else { 132. };
            footer.max.x -= reserve;
            surface(&p, footer, 8., FIELD, LINE);
            let response = interact(ui, footer, "pack-version-picker");
            label(
                &p.with_clip_rect(footer.shrink2(vec2(12., 1.))),
                footer.left_center() + vec2(13., 0.),
                Align2::LEFT_CENTER,
                &ellipsize(&p, &title, 11.5, false, footer.width() - 35.),
                11.5,
                false,
                WHITE,
            );
            chevron(
                &p,
                footer.right_center() - vec2(12., 0.),
                self.packs.release_open,
            );
            let mc_badge = rect(footer.right_top(), 10., 0., reserve - 69., footer.height());
            let ldr_badge = rect(mc_badge.right_top(), 6., 0., 53., footer.height());
            for (r, text) in [(mc_badge, minecraft), (ldr_badge, loader)] {
                surface(&p, r, 8., C::from_rgb(27, 23, 54), LINE);
                label(
                    &p.with_clip_rect(r),
                    r.center(),
                    Align2::CENTER_CENTER,
                    &text,
                    11.,
                    true,
                    LAVENDER,
                );
            }
            if response.clicked() && !self.busy {
                self.packs.release_open = !self.packs.release_open;
            }
        } else if let Some(Err(_error)) = self.packs.detail.as_ref().map(|d| &d.versions) {
            retry = small_button(
                ui,
                footer,
                "retry-pack-details",
                "No se pudieron cargar las versiones · Reintentar",
                false,
            )
            
            .clicked();
        } else {
            surface(&p, footer, 8., FIELD, LINE);
            center_notice(
                ui,
                footer,
                if self.packs.detail.is_none() {
                    "Consultando versiones…"
                } else {
                    "No hay versiones para este filtro."
                },
            );
        }
        if retry {
            self.packs.reset_detail();
            ui.ctx().request_repaint();
        }
    }

    fn paint_versions(&mut self, ui: &mut Ui, area: Rect, reduced_motion: bool) {
        if area.height() < 60. {
            return;
        }
        let p = ui.painter().clone();
        let w = (area.width() - 12.) / 2.;
        let left = rect(area.min, 0., 0., w, area.height());
        let right = left.translate(vec2(w + 12., 0.));
        let art = self.art.as_ref().unwrap();
        let edit = self.mode == Mode::Edit;
        surface(&p, right, 14., CARD, NONE);
        art.symbol(&p, 10, right.min + vec2(30., 29.), 25., VIOLET);
        label(
            &p.with_clip_rect(right),
            right.min + vec2(57., 29.),
            Align2::LEFT_CENTER,
            "Loader",
            16.,
            true,
            WHITE,
        );

        surface(&p, left, 14., CARD, NONE);
        art.symbol(&p, 9, left.min + vec2(28., 28.), 26., VIOLET);
        let heading = p.with_clip_rect(left);
        label(
            &heading,
            left.min + vec2(54., 21.),
            Align2::LEFT_CENTER,
            "Versión de Minecraft",
            16.,
            true,
            WHITE,
        );
        if edit {
            changed_outline(&p, left, 14., self.draft.version != self.original.version);
        }
        if edit && self.draft.version != self.original.version {
            diff_chip(
                &p,
                left.min + vec2(54., 40.),
                false,
                w - 66.,
                &self.original.version,
                Some(&self.draft.version),
            );
        } else {
            label(
                &heading,
                left.min + vec2(54., 39.),
                Align2::LEFT_CENTER,
                "Selecciona la versión que quieres usar.",
                11.5,
                false,
                MUTED,
            );
        }
        let field = rect(left.min, 14., 54., w - 28., 28.);
        let search = input(
            ui,
            Rect::from_min_max(field.min + vec2(22., 0.), field.max),
            "version-search",
            &mut self.query,
            "Buscar versión...",
            13.,
            30,
            false,
            !self.busy,
        )
        ;
        let search_focus = ui.ctx().animate_bool_with_time(
            search.id.with("focus-line"),
            search.has_focus(),
            if reduced_motion { 0. } else { 0.22 },
        );
        let icon_color = DIM.lerp_to_gamma(C::from_rgb(117, 56, 255), search_focus);
        magnifier_tinted(&p, field.left_center() + vec2(7., 0.), icon_color);
        p.hline(
            field.x_range(),
            field.bottom(),
            Stroke::new(1.5, C::from_white_alpha(46)),
        );
        if search_focus > 0.01 {
            let half = field.width() * 0.5 * search_focus;
            let mid = field.center().x;
            p.line_segment(
                [pos2(mid - half, field.bottom()), pos2(mid + half, field.bottom())],
                Stroke::new(2., C::from_rgb(117, 56, 255)),
            );
        }
        let drum = rect(left.min, 14., 90., w - 28., (left.height() - 102.).max(0.));
        if drum.height() >= 36. {
            let query = self.query.trim();
            let current = &self.draft.version;
            let latest_version = self.versions.first().map(String::as_str);
            let source = self.versions.iter().filter(|v| v.contains(query));
            let mut choices = source.collect::<Vec<_>>();
            if !current.is_empty() && current.contains(query) && !choices.contains(&current) {
                choices.insert(0, current);
            }
            let active = choices.iter().position(|v| **v == *current);
            let i = active.unwrap_or(0);
            let painter = p.with_clip_rect(drum);
            if choices.is_empty() {
                center_notice(ui, drum, "No se encontraron versiones coincidentes.");
            } else {
                const ROW: f32 = 46.;
                let center = Rect::from_center_size(drum.center(), vec2((drum.width() - 24.).max(40.), 44.));
                let hit = Rect::from_min_max(
                    pos2(field.left(), field.bottom() + 1.),
                    pos2(field.right(), drum.bottom()),
                );
                let response = ui.interact(
                    hit,
                    ui.make_persistent_id("minecraft-version-drum"),
                    Sense::click_and_drag(),
                );
                response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::WidgetType::SelectableLabel,
                        !self.busy,
                        true,
                        choices[i],
                    )
                });
                let limit = (choices.len() - 1) as f32;
                let mut target = i as f32;
                let animation = response.id.with(("scroll", query));
                let mut dragging = None;
                if !self.busy && response.enabled() {
                    if response.drag_started() {
                        self.version_drag_origin = Some(i as f32);
                        self.version_drag_position = i as f32;
                        response.request_focus();
                    }
                    if let Some(origin) = self.version_drag_origin {
                        if let Some(delta) = response.total_drag_delta() {
                            self.version_drag_position = (origin - delta.y / ROW).clamp(0., limit);
                        }
                        target = self.version_drag_position;
                        dragging = response.dragged().then_some(target);
                    }
                    if !response.dragged() {
                        self.version_drag_origin = None;
                    }
                    if response.clicked() {
                        response.request_focus();
                        if let Some(pointer) = response.interact_pointer_pos() {
                            let shown = ui.ctx().animate_value_with_time(
                                animation,
                                i as f32,
                                if reduced_motion { 0. } else { 0.13 },
                            );
                            target = (shown + (pointer.y - center.center().y) / ROW).round();
                        }
                    } else if dragging.is_none() && !response.drag_stopped() {
                        let mut steps = 0.;
                        if response.hovered() {
                            let wheel = ui.input(|inp| {
                                inp.events
                                    .iter()
                                    .filter_map(|e| match e {
                                        egui::Event::MouseWheel { delta, unit, .. } => {
                                            Some(match unit {
                                                egui::MouseWheelUnit::Point => delta.y / ROW,
                                                egui::MouseWheelUnit::Line => delta.y,
                                                egui::MouseWheelUnit::Page => delta.y * 7.,
                                            })
                                        }
                                        _ => None,
                                    })
                                    .sum::<f32>()
                            });
                            self.version_wheel += wheel;
                            let whole = self.version_wheel.trunc();
                            self.version_wheel -= whole;
                            steps -= whole;
                        } else {
                            self.version_wheel = 0.;
                        }
                        if response.has_focus() || search.has_focus() {
                            steps += ui.input_mut(|inp| {
                                (inp.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown)
                                    as i32
                                    - inp.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp)
                                        as i32) as f32
                            });
                        }
                        target += steps;
                    }
                }
                let selected = target.round().clamp(0., limit) as usize;
                let shown = if let Some(dragging) = dragging {
                    ui.ctx().animate_value_with_time(animation, dragging, 0.);
                    dragging
                } else {
                    ui.ctx().animate_value_with_time(
                        animation,
                        selected as f32,
                        if reduced_motion || search.changed() {
                            0.
                        } else {
                            0.13
                        },
                    )
                };
                if response.has_focus() {
                    p.rect_stroke(
                        drum,
                        12.,
                        Stroke::new(1.5, C::from_rgb(168, 85, 247)),
                        StrokeKind::Inside,
                    );
                }
                paint_version_lens(&painter, center);
                let pointer_pos = ui.input(|inp| inp.pointer.hover_pos());
                for index in (shown.floor() as usize).saturating_sub(3)
                    ..=(shown.ceil() as usize + 3).min(choices.len() - 1)
                {
                    let offset = index as f32 - shown;
                    let distance = offset.abs();
                    let y = center.center().y + ROW * offset;
                    let at = pos2(center.center().x, y + 1.);
                    let row_hovered = response.hovered()
                        && pointer_pos.is_some_and(|pos| {
                            drum.contains(pos) && (pos.y - y).abs() < ROW * 0.5
                        });
                    let neighbor = if row_hovered && distance >= 0.7 {
                        C::from_rgba_unmultiplied(255, 255, 255, 217)
                    } else {
                        C::from_rgba_unmultiplied(148, 163, 184, 115)
                    };
                    let far = C::from_rgba_unmultiplied(100, 116, 139, 51);
                    let (size, ink) = if distance < 1. {
                        (
                            23.5 - 7.5 * distance,
                            C::WHITE.lerp_to_gamma(neighbor, distance),
                        )
                    } else if distance < 2. {
                        (
                            16. - 2.5 * (distance - 1.),
                            neighbor.lerp_to_gamma(far, distance - 1.),
                        )
                    } else {
                        (13.5, far.gamma_multiply((3. - distance).clamp(0., 1.)))
                    };
                    let fade = ((1. - (y - drum.center().y).abs() / (drum.height() * 0.5)) / 0.24)
                        .clamp(0., 1.);
                    if distance < 0.7 {
                        let strength = (1. - distance / 0.7).max(0.);
                        paint_version_glow(
                            &painter,
                            at,
                            choices[index],
                            size,
                            strength,
                            fade,
                        );
                    } else {
                        label(
                            &painter,
                            at,
                            Align2::CENTER_CENTER,
                            choices[index],
                            size,
                            false,
                            ink.gamma_multiply(fade),
                        );
                    }
                    if distance < 0.65 && latest_version == Some(choices[index].as_str()) {
                        let tag_alpha = ((1. - distance / 0.65) * fade).clamp(0., 1.);
                        let tag_text = "Último";
                        let tw = text_width(&painter, tag_text, 9., true) + 14.;
                        let tag_rect = Rect::from_center_size(
                            pos2(center.right() - 18. - tw * 0.5, y),
                            vec2(tw, 17.),
                        );
                        painter.rect_filled(
                            tag_rect,
                            8.5,
                            C::from_rgba_unmultiplied(139, 92, 246, (42. * tag_alpha) as u8),
                        );
                        label(
                            &painter,
                            tag_rect.center(),
                            Align2::CENTER_CENTER,
                            tag_text,
                            9.,
                            true,
                            C::from_rgba_unmultiplied(196, 181, 253, (255. * tag_alpha) as u8),
                        );
                    }
                }
                if !self.busy
                    && response.enabled()
                    && dragging.is_none()
                    && (active.is_some() || search.changed() || target != i as f32)
                    && choices[selected] != current
                {
                    self.draft.version = choices[selected].to_string();
                    self.draft.loader_version.clear();
                    self.java_major_anchor = None;
                }
            }
        }
        self.paint_loaders(ui, right);
    }

    fn paint_loaders(&mut self, ui: &mut Ui, panel: Rect) {
        let p = ui.painter().with_clip_rect(panel);
        let mc = self.draft.version.clone();
        if self.loader_request.is_none() && !self.loader_versions.contains_key(&mc) {
            self.loader_request = Some(mc.clone());
            let request = mc.clone();
            self.background(move || {
                let client = instance_catalog::loader_agent();
                let set = std::thread::scope(|scope| {
                    let fetch =
                        |loader| instance_catalog::loader_versions(&client, loader, &request);
                    let workers = LOADERS[1..]
                        .iter()
                        .map(|loader| scope.spawn(move || fetch(loader)))
                        .collect::<Vec<_>>();
                    let mut versions = workers.into_iter().map(|w| {
                        w.join()
                            .unwrap_or_else(|_| Err("No se pudo consultar el loader.".into()))
                    });
                    std::array::from_fn(|_| versions.next().unwrap())
                });
                ResultMessage::Loaders(request, set)
            });
        }
        let set = self.loader_versions.get(&mc);
        let edit = self.mode == Mode::Edit;
        let compact = panel.height() < 210.;
        let is_current = self.original.version == mc
            && self.original.loader == self.draft.loader
            && self.mode == Mode::Edit;
        if is_current && self.draft.loader_version.is_empty() {
            self.draft
                .loader_version
                .clone_from(&self.original.loader_version);
        }
        // Keep the installed loader on Edit, including a version the server has since removed.
        if let Some(set) = set
            && let Some(i) = LOADERS.iter().position(|name| *name == self.draft.loader)
            && i != 0
            && !is_current
            && self.draft.loader_version.is_empty()
        {
            if set[i - 1].as_ref().is_ok_and(Vec::is_empty)
                && let Some(replacement) = set
                    .iter()
                    .position(|v| v.as_ref().is_ok_and(|v| !v.is_empty()))
            {
                self.draft.loader = LOADERS[replacement + 1].into();
            }
            if let Some(index) = LOADERS.iter().position(|name| *name == self.draft.loader)
                && index != 0
                && let Ok(versions) = &set[index - 1]
                && let Some(v) = versions
                    .iter()
                    .find(|v| v.recommended)
                    .or_else(|| versions.first())
            {
                self.draft.loader_version.clone_from(&v.version);
            }
        }

        let size = (panel.width() - 30. - 12.) / 3.;
        let first_row = if compact { 45. } else { 53. };
        let tab_h = if compact { 24. } else { 29. };
        let tab_gap = if compact { 3. } else { 6. };
        let colors = [
            C::from_rgb(74, 222, 128),
            LAVENDER,
            MUTED,
            C::from_rgb(251, 146, 60),
            C::from_rgb(192, 132, 252),
        ];
        let art = self.art.as_ref().unwrap();
        if edit {
            let orig = loader_label(&self.original.loader, &self.original.loader_version);
            let next = loader_label(&self.draft.loader, &self.draft.loader_version);
            diff_chip(
                &p,
                panel.right_top() + vec2(-14., 29.),
                true,
                (panel.width() - 125.).max(72.),
                &orig,
                Some(&next),
            );
            changed_outline(&p, panel, 14., orig != next);
        }
        for (i, loader) in LOADERS.into_iter().enumerate() {
            let (col, row) = ((i % 3) as f32, (i / 3) as f32);
            let cell = rect(
                panel.min,
                15. + col * (size + 6.),
                first_row + row * (tab_h + tab_gap),
                size,
                tab_h,
            );
            let active = self.draft.loader == loader;
            let versions = set.and_then(|s| i.checked_sub(1).map(|i| &s[i]));
            let installed = self.mode == Mode::Edit
                && self.original.version == mc
                && self.original.loader == loader;
            let enabled =
                !versions.is_some_and(|r| r.as_ref().is_ok_and(Vec::is_empty)) || installed;
            let _hint = match versions {
                Some(Ok(v)) if !v.is_empty() => format!("{} versiones", v.len()),
                Some(Ok(_)) if !installed => format!("{loader} no disponible para Minecraft {mc}"),
                Some(Err(e)) => e.clone(),
                _ => loader.into(),
            };
            let click = interact(ui, cell, ("loader", i));
            let tint = if enabled || active {
                colors[i]
            } else {
                colors[i].gamma_multiply(0.34)
            };
            let ink = if active {
                WHITE
            } else if enabled {
                MUTED
            } else {
                DIM.gamma_multiply(0.5)
            };
            surface(
                &p,
                cell,
                8.,
                if active {
                    C::from_rgb(34, 22, 67)
                } else {
                    C::from_white_alpha(7)
                },
                if active {
                    C::from_rgb(117, 56, 255)
                } else if click.hovered() && enabled {
                    LINE
                } else {
                    NONE
                },
            );
            let font = if size > 66. { 12. } else { 10.5 };
            let use_icon = size >= 58. && text_width(&p, loader, font, true) + 18. < size;
            if use_icon {
                let x = cell.center().x - (text_width(&p, loader, font, true) + 15.) / 2.;
                art.control(&p, i, pos2(x + 6., cell.center().y), 13., tint);
                label(
                    &p.with_clip_rect(cell),
                    pos2(x + 19., cell.center().y),
                    Align2::LEFT_CENTER,
                    loader,
                    font,
                    true,
                    ink,
                );
            } else {
                label(
                    &p.with_clip_rect(cell),
                    cell.center(),
                    Align2::CENTER_CENTER,
                    loader,
                    font,
                    true,
                    ink,
                );
            }
            let clicked = enabled && click.clicked();
            if clicked && !self.busy && !active {
                self.draft.loader = loader.into();
                self.draft.loader_version = if installed {
                    self.original.loader_version.clone()
                } else {
                    versions
                        .and_then(|v| v.as_ref().ok())
                        .and_then(|v| v.iter().find(|r| r.recommended).or_else(|| v.first()))
                        .map(|v| v.version.clone())
                        .unwrap_or_default()
                };
            }
        }

        let list_y = first_row + 2. * tab_h + tab_gap + if compact { 26. } else { 46. };
        let list = Rect::from_min_max(panel.min + vec2(23., list_y), panel.max - vec2(23., 9.));
        let loader = self.draft.loader.as_str();
        let header = if loader == "Vanilla" {
            format!("Minecraft {mc} sin loader")
        } else {
            format!("Versión de {loader} ({mc})")
        };
        let selected_version = if loader == "Vanilla" {
            "Sin mods"
        } else {
            &self.draft.loader_version
        };
        let badge_w = if selected_version.is_empty() {
            0.
        } else {
            text_width(&p, selected_version, 10., true) + 15.
        };
        let header_rect = rect(panel.min, 24., list_y - 30., panel.width() - 48., 23.);
        label(
            &p.with_clip_rect(header_rect),
            header_rect.left_center(),
            Align2::LEFT_CENTER,
            &ellipsize(&p, &header, 11.5, true, header_rect.width() - badge_w - 5.),
            11.5,
            true,
            MUTED,
        );
        if badge_w > 0. {
            status_badge(
                &p,
                header_rect.right_center(),
                selected_version,
                LAVENDER,
                false,
            );
        }
        if loader == "Vanilla" {
            label(
                &p.with_clip_rect(panel),
                list.center_top() + vec2(0., 17.),
                Align2::CENTER_CENTER,
                "Minecraft puro",
                12.,
                true,
                C::from_rgb(134, 239, 172),
            );
            return;
        }
        let versions = LOADERS[1..]
            .iter()
            .position(|s| *s == loader)
            .and_then(|i| set.map(|set| &set[i]));
        let releases = versions
            .and_then(|v| v.as_ref().ok())
            .map_or(&[][..], Vec::as_slice);
        let current = (self.mode == Mode::Edit
            && self.original.version == mc
            && self.original.loader == loader
            && !self.original.loader_version.is_empty())
        .then_some(self.original.loader_version.as_str());
        let mut picked = None;
        let mut retry = false;
        rows(ui, list, ("loader-list", &mc, loader), |ui| {
            if let Some(original) = current
                && !releases.iter().any(|v| v.version == original)
            {
                let r = ui.allocate_space(vec2(list.width() - 4., 32.)).1;
                if loader_row(
                    ui,
                    r,
                    "loader-current",
                    original,
                    true,
                    false,
                    self.draft.loader_version == original,
                )
                .clicked()
                {
                    picked = Some(original.to_owned());
                }
            }
            for release in releases {
                let r = ui.allocate_space(vec2(list.width() - 4., 32.)).1;
                if loader_row(
                    ui,
                    r,
                    ("loader-release", &release.version),
                    &release.version,
                    Some(release.version.as_str()) == current,
                    release.recommended,
                    self.draft.loader_version == release.version,
                )
                
                .clicked()
                {
                    picked = Some(release.version.clone());
                }
            }
            if releases.is_empty() {
                match versions {
                    Some(Err(_e)) => {
                        let row = ui.allocate_space(vec2(list.width() - 9., 27.)).1;
                        retry =
                            small_button(ui, row, "retry-loaders", "Reintentar consulta", false)
                                
                                .clicked();
                    }
                    Some(Ok(_)) if current.is_none() => {
                        ui.label(
                            egui::RichText::new("No hay versiones compatibles.")
                                .size(12.)
                                .color(MUTED),
                        );
                    }
                    None => {
                        ui.label(
                            egui::RichText::new("Cargando versiones…")
                                .size(12.)
                                .color(MUTED),
                        );
                    }
                    _ => {}
                }
            }
        });
        if !self.busy {
            if let Some(v) = picked {
                self.draft.loader_version = v;
            }
            if retry {
                self.loader_versions.remove(&mc);
                ui.ctx().request_repaint();
            }
        }
    }

    fn paint_java(&mut self, ui: &mut Ui, area: Rect) -> bool {
        let p = ui.painter().clone();
        let art = self.art.as_ref().unwrap();
        let compact = area.height() < 460.;
        let h = (220. + (area.height() - 502.) * 0.575).clamp(172., 375.);
        let java = rect(area.min, 0., 0., area.width(), h);
        let jvm = rect(
            area.min,
            0.,
            h + 12.,
            area.width(),
            (area.height() - h - 12.).max(0.),
        );
        surface(&p, java, 14., CARD, NONE);
        surface(&p, jvm, 14., CARD, NONE);
        art.symbol(&p, 11, java.min + vec2(30., 27.), 25., VIOLET);
        label(
            &p,
            java.min + vec2(54., 27.),
            Align2::LEFT_CENTER,
            "Java Runtime",
            16.,
            true,
            WHITE,
        );
        let rec = instances::recommended_java(&self.draft.version);
        let wide = java.width() >= 454.;
        let filter = rect(
            java.right_top(),
            if wide { -238. } else { -177. },
            14.,
            if wide { 146. } else { 87. },
            26.,
        );
        let x = 54. + text_width(&p, "Java Runtime", 16., true) + 10.;
        for title in [format!("Recomendado: Java {rec}"), format!("Java {rec}")] {
            let w = text_width(&p, &title, 11.5, true) + 19.;
            if java.left() + x + w > filter.left() + 2. {
                continue;
            }
            let badge = rect(java.min, x, 17., w, 22.);
            surface(&p, badge, 11., C::from_rgb(35, 27, 66), NONE);
            label(
                &p,
                badge.center(),
                Align2::CENTER_CENTER,
                &title,
                11.5,
                true,
                LAVENDER,
            );
            break;
        }
        let filter_click = interact(ui, filter, "java-filter")
            ;
        let check = Rect::from_center_size(filter.left_center() + vec2(14., 0.), vec2(15., 15.));
        surface(
            &p,
            check,
            4.,
            if self.java_recommended {
                C::from_rgb(143, 84, 255)
            } else {
                C::from_white_alpha(15)
            },
            if self.java_recommended {
                VIOLET
            } else {
                C::from_white_alpha(if filter_click.hovered() { 110 } else { 71 })
            },
        );
        if self.java_recommended {
            let at = check.center();
            p.line(
                [at + vec2(-4., 0.), at + vec2(-1., 3.), at + vec2(4., -3.)].to_vec(),
                Stroke::new(1.4, WHITE),
            );
        }
        label(
            &p,
            filter.left_center() + vec2(28., 0.),
            Align2::LEFT_CENTER,
            if wide {
                "Solo Recomendado"
            } else {
                "Solo recom."
            },
            12.,
            true,
            C::from_rgb(203, 213, 225),
        );
        if filter_click.clicked() && !self.busy {
            self.java_recommended = !self.java_recommended;
        }
        let refresh = icon_button(
            ui,
            rect(java.right_top(), -80., 14., 28., 26.),
            "java-refresh",
            "Detectar instalaciones de Java",
            art,
            5,
        )
        .clicked()
            && !self.busy;
        let folder = icon_button(
            ui,
            rect(java.right_top(), -43., 14., 28., 26.),
            "java-file",
            "Examinar ejecutable de Java · Clic derecho para restablecer",
            art,
            6,
        );
        let browse = folder.clicked() && !self.busy;
        folder.context_menu(|ui| {
            if ui
                .add_enabled(!self.busy, egui::Button::new("Usar Java automáticamente"))
                .clicked()
            {
                self.draft.java.clear();
                self.draft.java_runtime = None;
                self.java_pick_latest = false;
                ui.close();
            }
        });
        if refresh {
            self.refresh_java();
        }
        let edit = self.mode == Mode::Edit;
        self.paint_java_picker(ui, java, rec, compact);
        if jvm.height() < 72. {
            return browse;
        }
        let row_h = (jvm.height() * 0.25).clamp(48., 75.);
        let jvm_w = jvm.width();
        let min_at = jvm.min + vec2(19., if compact { 8. } else { 15. });
        let max_at = min_at + vec2(0., row_h);
        let min_cap = self.draft.max_ram.max(512);
        let system_ram = system_memory();
        let max_end = self
            .draft
            .max_ram
            .max(self.original.max_ram)
            .max(system_ram.unwrap_or(16384));
        let ram_changed = (self.draft.min_ram, self.draft.max_ram)
            != (self.original.min_ram, self.original.max_ram);
        let jvm_changed = self.draft.jvm != self.original.jvm;
        if edit {
            let pair = |draft: &Draft| {
                format!(
                    "{} / {} (Xms / Xmx)",
                    ram_label(draft.min_ram),
                    ram_label(draft.max_ram)
                )
            };
            diff_chip(
                &p,
                min_at + vec2(jvm_w - 111., 11.),
                true,
                (jvm_w - 293.).max(80.),
                &pair(&self.original),
                Some(&pair(&self.draft)),
            );
            changed_outline(&p, jvm, 14., ram_changed || jvm_changed);
        }
        let art = self.art.as_ref().unwrap();
        for at in [min_at, max_at] {
            art.control(&p, 7, at + vec2(8., 11.), 15., LAVENDER);
        }
        paint_slider(
            ui,
            min_at,
            jvm_w - 38.,
            "RAM mínima al iniciar  -Xms",
            "ram-min",
            &mut self.draft.min_ram,
            min_cap,
            self.busy,
            &format!("Hasta: {}", ram_label(min_cap)),
            "",
            row_h < 58.,
        );
        paint_slider(
            ui,
            max_at,
            jvm_w - 38.,
            "RAM máxima  -Xmx",
            "ram-max",
            &mut self.draft.max_ram,
            max_end,
            self.busy,
            &ram_label(max_end),
            &system_ram
                .map(|mb| format!("RAM del sistema: {}", ram_label(mb)))
                .unwrap_or_default(),
            row_h < 58.,
        );
        if self.draft.max_ram < self.draft.min_ram {
            self.draft.min_ram = self.draft.max_ram;
        }
        let args_y = max_at.y + row_h;
        if args_y + 23. >= jvm.bottom() {
            return browse;
        }
        label(
            &p,
            pos2(min_at.x, args_y + 8.),
            Align2::LEFT_CENTER,
            "›_   Argumentos JVM",
            12.5,
            true,
            WHITE,
        );
        if edit {
            let preview = |value: &str| {
                if value.is_empty() {
                    "ninguno".to_owned()
                } else {
                    value.replace(['\r', '\n'], " ")
                }
            };
            diff_chip(
                &p,
                pos2(jvm.right() - 26., args_y + 8.),
                true,
                (jvm_w * 0.52).max(80.),
                &preview(&self.original.jvm),
                Some(&preview(&self.draft.jvm)),
            );
        }
        let args = Rect::from_min_max(pos2(min_at.x, args_y + 24.), jvm.max - vec2(19., 15.));
        if args.height() > 16. {
            surface(
                &p,
                args,
                9.,
                FIELD,
                if edit && jvm_changed {
                    AMBER.gamma_multiply(0.75)
                } else {
                    LINE
                },
            );
            let widget = egui::TextEdit::multiline(&mut self.draft.jvm)
                .id_salt("jvm-args")
                .font(FontId::monospace(11.))
                .text_color(WHITE)
                .frame(egui::Frame::NONE)
                .hint_text("-XX:+UseG1GC -XX:+ParallelRefProcEnabled")
                .interactive(!self.busy)
                .desired_rows(2)
                .desired_width(args.width() - 20.);
            ui.scope_builder(egui::UiBuilder::new().max_rect(args), |ui| {
                ui.set_clip_rect(args.shrink(3.));
                ui.put(args.shrink(5.), widget);
            });
        }
        browse
    }
    fn paint_java_picker(&mut self, ui: &mut Ui, card: Rect, recommended: u32, compact: bool) {
        let p = ui.painter().with_clip_rect(card);
        let pad = if compact { 17. } else { 25. };
        let table = Rect::from_min_max(card.min + vec2(pad, 58.), card.max - vec2(pad + 3., 20.));
        let vendor = self.java_vendor;
        if let std::collections::hash_map::Entry::Vacant(entry) = self.java_majors.entry(vendor) {
            entry.insert(None);
            self.background(move || {
                ResultMessage::Majors(vendor, instance_catalog::java_majors(vendor))
            });
        }
        let mut majors = self
            .java_majors
            .get(&vendor)
            .and_then(Option::as_ref)
            .and_then(|r| r.as_ref().ok())
            .filter(|list| !list.is_empty())
            .cloned()
            .unwrap_or_else(|| JAVA_VENDORS[vendor].defaults.to_vec());
        if let Some(rt) = &self.draft.java_runtime
            && rt.vendor == JAVA_VENDORS[vendor].id
            && !majors.contains(&rt.major)
        {
            majors.insert(0, rt.major);
        }
        let rec = if majors.contains(&recommended) {
            recommended
        } else {
            majors[0]
        };
        let major = if self.java_recommended {
            rec
        } else {
            self.java_major
                .filter(|m| majors.contains(m))
                .unwrap_or(rec)
        };
        self.java_major = Some(major);
        let key = (vendor, major);
        if !self.java_builds.contains_key(&key) {
            if self.java_builds.len() >= 12 {
                self.java_builds.retain(|_, value| value.is_none());
            }
            // Requests are only created when their column is visible. Cap in-flight work if switching rapidly.
            if self.java_builds.values().filter(|v| v.is_none()).count() < 3 {
                self.java_builds.insert(key, None);
                self.background(move || {
                    ResultMessage::Builds(key, instance_catalog::java_builds(vendor, major))
                });
            }
        }
        let builds = self.java_builds.get(&key).and_then(Option::as_ref);
        if self.java_pick_latest && !self.busy {
            self.draft.java.clear();
            self.draft.java_runtime = builds
                .and_then(|r| r.as_ref().ok())
                .and_then(|b| b.first())
                .map(|build| build.runtime.clone());
        }

        let vendor_w = (table.width() * 0.33).min(183.);
        let major_w = (table.width() * 0.215).min(118.);
        let edges = [0., vendor_w, vendor_w + major_w, table.width()];
        let pad = if compact { 9. } else { 25. };
        let mut columns = [table; 3];
        for (i, title) in ["DISTRIBUIDOR", "VERSIÓN", "VERSIONES DISPONIBLES"]
            .into_iter()
            .enumerate()
        {
            let x = table.left() + edges[i];
            let end = table.left() + edges[i + 1] - if i == 2 { 0. } else { pad };
            let title_rect = Rect::from_min_max(pos2(x, table.top()), pos2(end, table.top() + 23.));
            label(
                &p.with_clip_rect(title_rect),
                title_rect.left_center() + vec2(3., 0.),
                Align2::LEFT_CENTER,
                title,
                11.,
                true,
                MUTED,
            );
            columns[i] = Rect::from_min_max(
                title_rect.left_bottom() + vec2(0., 10.),
                pos2(end, table.bottom()),
            );
            if i == 2 && title_rect.width() > 233. {
                let count = match builds {
                    Some(Ok(list)) => format!(
                        "{} disponible{}",
                        list.len(),
                        if list.len() == 1 { "" } else { "s" }
                    ),
                    Some(Err(_)) => "Sin conexión".into(),
                    None => "Buscando…".into(),
                };
                label(
                    &p,
                    title_rect.right_center() - vec2(4., 0.),
                    Align2::RIGHT_CENTER,
                    &count,
                    9.5,
                    false,
                    DIM,
                );
            }
        }

        let icons = self.java_icons.get_or_insert_with(|| {
            [
                include_bytes!("../home/java-vendors/mojang.png").as_slice(),
                include_bytes!("../home/java-vendors/adoptium.png").as_slice(),
                include_bytes!("../home/java-vendors/zulu.png").as_slice(),
                include_bytes!("../home/java-vendors/semeru.png").as_slice(),
            ]
            .into_iter()
            .map(|png| {
                let rgba = image::load_from_memory(png).unwrap().to_rgba8();
                load_image(
                    ui.ctx(),
                    "java-vendor-icon",
                    &rgba,
                    egui::TextureOptions::LINEAR,
                )
            })
            .collect()
        });
        let mut pick_vendor = None;
        rows(ui, columns[0], "java-vendors", |ui| {
            for (i, entry) in JAVA_VENDORS.iter().enumerate() {
                let row = ui
                    .allocate_space(vec2(
                        columns[0].width() - 3.,
                        if compact { 34. } else { 50. },
                    ))
                    .1;
                let response = interact(ui, row, ("java-vendor", entry.id));
                response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::WidgetType::SelectableLabel,
                        !self.busy,
                        vendor == i,
                        entry.label,
                    )
                });
                let paint = ui.painter().with_clip_rect(ui.clip_rect().intersect(row));
                surface(
                    &paint,
                    row,
                    9.,
                    if i == vendor || response.hovered() {
                        C::from_rgb(32, 20, 73)
                    } else {
                        C::from_rgb(20, 19, 38)
                    },
                    if i == vendor { VIOLET } else { NONE },
                );
                let inset = if compact { 17. } else { 28. };
                let icon_size = if compact { 20. } else { 28. };
                let icon = Rect::from_center_size(
                    row.left_center() + vec2(inset, 0.),
                    vec2(icon_size, icon_size),
                );
                paint.image(icons[i].id(), icon, UV, WHITE);
                let title_at = pos2(
                    icon.right() + if compact { 7. } else { 13. },
                    row.center().y - 7.,
                );
                let name = ellipsize(
                    &paint,
                    entry.label,
                    13.5,
                    true,
                    row.right() - title_at.x - 8.,
                );
                label(
                    &paint,
                    title_at,
                    Align2::LEFT_CENTER,
                    &name,
                    13.5,
                    true,
                    WHITE,
                );
                label(
                    &paint,
                    title_at + vec2(0., 15.),
                    Align2::LEFT_CENTER,
                    entry.sub,
                    10.5,
                    false,
                    MUTED,
                );
                if response.clicked() && vendor != i {
                    pick_vendor = Some(i);
                }
            }
        });
        let mut pick_major = None;
        let anchor = (
            vendor,
            major,
            if self.java_recommended {
                0
            } else {
                majors.iter().position(|m| *m == major).unwrap_or(0)
            },
        );
        let reveal_major = self.java_major_anchor.replace(anchor) != Some(anchor);
        rows(
            ui,
            columns[1],
            ("java-majors", vendor, self.java_recommended),
            |ui| {
                for m in majors
                    .into_iter()
                    .filter(|m| !self.java_recommended || *m == major)
                {
                    let row = ui
                        .allocate_space(vec2(
                            columns[1].width() - 6.,
                            if compact { 28. } else { 35. },
                        ))
                        .1;
                    if m == major && reveal_major && !ui.clip_rect().contains_rect(row) {
                        ui.scroll_to_rect(row, Some(egui::Align::Center));
                    }
                    if small_button(ui, row, ("java-major", m), &format!("Java {m}"), m == major)
                        .clicked()
                        && m != major
                    {
                        pick_major = Some(m);
                    }
                }
            },
        );

        let original = self.original.java_runtime.as_ref();
        let runtime = self.draft.java_runtime.as_ref();
        let matching = |rt: &instance_catalog::JavaRuntime| {
            rt.vendor == JAVA_VENDORS[vendor].id && rt.major == major
        };
        let exact = |a: &instance_catalog::JavaRuntime, b: &instance_catalog::JavaRuntime| {
            a.vendor == b.vendor && a.major == b.major && a.name == b.name
        };
        let mut picked = None;
        let mut retry = false;
        let available = builds
            .and_then(|r| r.as_ref().ok())
            .map_or(&[][..], Vec::as_slice);
        rows(ui, columns[2], ("java-builds", key), |ui| {
            let width = columns[2].width();
            let height = if compact { 33. } else { 42. };
            let slot = |ui: &mut Ui| ui.allocate_space(vec2((width - 1.).max(1.), height)).1;
            let local_path = &self.draft.java;
            if !local_path.is_empty()
                && !available
                    .iter()
                    .any(|b| b.runtime.is_installed_at(local_path))
            {
                let r = slot(ui);
                java_build_row(ui, r, "java-manual", "Java local", local_path, true, true);
            }
            if let Some(rt) = original.filter(|rt| matching(rt))
                && !available.iter().any(|b| exact(&b.runtime, rt))
            {
                let r = slot(ui);
                let installed = self
                    .java
                    .as_ref()
                    .is_some_and(|list| list.iter().any(|(_, path)| rt.is_installed_at(path)));
                if java_build_row(
                    ui,
                    r,
                    "java-build-current",
                    &format!("Java {}", rt.major),
                    &rt.name,
                    installed,
                    runtime.is_some_and(|r| exact(r, rt)),
                )
                .clicked()
                {
                    picked = Some(rt.clone());
                }
            }
            for b in available {
                let installed = self.java.as_ref().is_some_and(|list| {
                    list.iter().any(|(major, path)| {
                        *major == b.runtime.major && b.runtime.is_installed_at(path)
                    })
                });
                let active = runtime.is_some_and(|r| exact(r, &b.runtime))
                    || (!local_path.is_empty() && b.runtime.is_installed_at(local_path));
                let day = b.date.get(..10).unwrap_or(&b.date);
                let info = if day.is_empty() {
                    b.runtime.name.clone()
                } else {
                    format!("{} · {day}", b.runtime.name)
                };
                let r = slot(ui);
                if java_build_row(
                    ui,
                    r,
                    ("java-build", &b.runtime.name),
                    &b.version,
                    &info,
                    installed,
                    active,
                )
                
                .clicked()
                    && !active
                {
                    picked = Some(b.runtime.clone());
                }
            }
            match builds {
                None => {
                    ui.label(
                        egui::RichText::new("Buscando builds…")
                            .size(12.)
                            .color(MUTED),
                    );
                }
                Some(Ok(list)) if list.is_empty() => {
                    ui.label(
                        egui::RichText::new(format!(
                            "No hay versiones de Java {major} para Windows x64"
                        ))
                        .size(12.)
                        .color(MUTED),
                    );
                }
                Some(Err(_e)) => {
                    let row = ui.allocate_space(vec2(columns[2].width() - 8., 27.)).1;
                    retry = small_button(
                        ui,
                        row,
                        "java-build-retry",
                        "Sin conexión · Reintentar",
                        false,
                    )
                    
                    .clicked();
                }
                _ => {}
            }
        });
        if !self.busy {
            if let Some(i) = pick_vendor {
                self.java_vendor = i;
                self.java_major = None;
                self.java_pick_latest = true;
                self.draft.java.clear();
                self.draft.java_runtime = None;
                ui.ctx().request_repaint();
            }
            if let Some(m) = pick_major {
                self.java_major = Some(m);
                self.java_pick_latest = true;
                self.draft.java.clear();
                self.draft.java_runtime = None;
                ui.ctx().request_repaint();
            }
            if let Some(build) = picked {
                self.draft.java.clear();
                self.draft.java_runtime = Some(build);
                self.java_pick_latest = false;
            }
            if retry {
                self.java_builds.remove(&key);
                if self
                    .java_majors
                    .get(&vendor)
                    .is_some_and(|m| m.as_ref().is_some_and(Result::is_err))
                {
                    self.java_majors.remove(&vendor);
                }
                ui.ctx().request_repaint();
            }
        }
    }
}

fn rect(origin: Pos2, x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(origin + vec2(x, y), vec2(w.max(0.), h.max(0.)))
}

fn rows(ui: &mut Ui, area: Rect, id: impl std::hash::Hash, show: impl FnOnce(&mut Ui)) {
    if area.height() < 12. || area.width() < 20. {
        return;
    }
    ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
        ui.set_clip_rect(area);
        ui.spacing_mut().item_spacing.y = 3.;
        egui::ScrollArea::vertical()
            .id_salt(id)
            .max_height(area.height())
            .auto_shrink([false, true])
            .show(ui, show);
    });
}

fn paint_pack_description(
    ui: &mut Ui,
    body: &[DescriptionBlock],
    textures: &HashMap<String, TextureHandle>,
) {
    let width = ui.available_width().max(1.);
    for block in body {
        match block {
            DescriptionBlock::Image {
                url,
                alt,
                link,
                heading,
            } => {
                if let Some(texture) = textures.get(url) {
                    let native = texture.size_vec2();
                    let scale = (width / native.x).min(1.);
                    let scale = if *heading > 0 && native.x > native.y * 3. {
                        scale.min(34. / native.y)
                    } else {
                        scale
                    };
                    let size = native * scale;
                    let (r, response) = ui.allocate_exact_size(
                        size,
                        if link.is_some() {
                            Sense::click()
                        } else {
                            Sense::hover()
                        },
                    );
                    ui.painter().image(texture.id(), r, UV, WHITE);
                    if *heading > 0 {
                        ui.add_space(2.);
                    }
                    if response.clicked()
                        && let Some(link) = link
                    {
                        open_pack_url(link);
                    }
                } else if !alt.is_empty() {
                    ui.label(egui::RichText::new(alt).color(MUTED).size(12.));
                }
            }
            DescriptionBlock::Line { heading, fragments } => {
                let size = match heading {
                    1 => 16.,
                    2 => 14.5,
                    3 => 13.5,
                    6 => 11.5,
                    _ => 12.5,
                };
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(0., 2.);
                    for part in fragments {
                        let mut text = part.text.as_str();
                        if let Some(rest) = text.strip_prefix('✔') {
                            let (mark, _) =
                                ui.allocate_exact_size(vec2(19., size + 3.), Sense::hover());
                            let c = mark.center();
                            ui.painter().add(egui::Shape::line(
                                vec![c + vec2(-6., 0.), c + vec2(-2., 3.5), c + vec2(4., -3.5)],
                                Stroke::new(2.2, C::from_rgb(139, 102, 218)),
                            ));
                            text = rest.trim_start_matches('\u{fe0f}').trim_start();
                        }
                        if text.is_empty() {
                            continue;
                        }
                        let mut rich = egui::RichText::new(text).size(size).color(WHITE);
                        if part.bold || *heading > 0 {
                            rich = rich.family(FontFamily::Name("ika-semibold".into()));
                        }
                        if let Some(link) = &part.link {
                            if ui
                                .add(
                                    egui::Label::new(rich.color(LAVENDER).underline())
                                        .sense(Sense::click()),
                                )
                                
                                .clicked()
                            {
                                open_pack_url(link);
                            }
                        } else {
                            ui.label(rich);
                        }
                    }
                });
            }
        }
    }
}

fn open_pack_url(url: &str) {
    if let Some(url) = modpacks::description_url(url, false) {
        let _ = crate::dock::open_target(&url);
    }
}

fn chevron(p: &Painter, center: Pos2, open: bool) {
    let up = if open { -1. } else { 1. };
    p.add(egui::Shape::line(
        vec![
            center + vec2(-3., -2. * up),
            center + vec2(0., up),
            center + vec2(3., -2. * up),
        ],
        Stroke::new(1.2, LAVENDER),
    ));
}

fn center_notice(ui: &Ui, area: Rect, text: &str) {
    label(
        &ui.painter().with_clip_rect(area),
        area.center(),
        Align2::CENTER_CENTER,
        text,
        12.,
        false,
        MUTED,
    );
}

fn list_row(
    ui: &mut Ui,
    width: f32,
    height: f32,
    id: impl std::hash::Hash,
    title: &str,
    info: &str,
    active: bool,
) -> Response {
    let r = ui.allocate_space(vec2((width - 9.).max(12.), height)).1;
    list_row_at(ui, r, id, title, info, active)
}

fn java_build_row(
    ui: &Ui,
    r: Rect,
    id: impl std::hash::Hash,
    version: &str,
    info: &str,
    installed: bool,
    active: bool,
) -> Response {
    let click = interact(ui, r, id);
    let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(r));
    surface(
        &p,
        r,
        8.,
        if active {
            C::from_rgb(32, 20, 73)
        } else {
            C::from_rgb(20, 19, 38)
        },
        if active {
            C::from_rgb(129, 58, 255)
        } else if click.hovered() {
            LINE
        } else {
            NONE
        },
    );
    let at = r.left_center() + vec2(12., 0.);
    let room = r.width() - 22.;
    let shown = ellipsize(&p, version, 13.5, true, room.min(90.));
    label(&p, at, Align2::LEFT_CENTER, &shown, 13.5, true, WHITE);
    let meta = at + vec2(text_width(&p, &shown, 13.5, true) + 10., 0.);
    let check = r.right_center() - vec2(17., 0.);
    if active {
        p.line(
            [
                check + vec2(-4., 0.),
                check + vec2(-1., 3.),
                check + vec2(4., -3.),
            ]
            .to_vec(),
            Stroke::new(1.45, WHITE),
        );
    }
    let tag = if installed { "Instalado" } else { "Descargar" };
    let w = text_width(&p, tag, 10.5, true) + 18.;
    let end = if active {
        check.x - 11.
    } else {
        r.right() - 10.
    };
    let tint = if installed {
        C::from_rgb(52, 211, 153)
    } else {
        C::from_rgb(196, 181, 253)
    };
    let tag_rect = rect(pos2(end, r.center().y), -w, -8.5, w, 17.);
    if tag_rect.left() > meta.x - 4. {
        surface(
            &p,
            tag_rect,
            8.,
            tint.gamma_multiply(0.12),
            tint.gamma_multiply(0.31),
        );
        label(
            &p,
            tag_rect.center(),
            Align2::CENTER_CENTER,
            tag,
            10.5,
            true,
            tint,
        );
        let rest = tag_rect.left() - meta.x - 9.;
        if rest > 12. {
            label(
                &p,
                meta,
                Align2::LEFT_CENTER,
                &ellipsize(&p, info, 11.5, true, rest),
                11.5,
                true,
                C::from_rgb(135, 130, 162),
            );
        }
    }
    click
}

fn loader_label(loader: &str, version: &str) -> String {
    if version.is_empty() || loader == "Vanilla" {
        loader.to_owned()
    } else {
        format!("{loader} {version}")
    }
}

fn status_badge(p: &Painter, at: Pos2, text: &str, tint: C, left: bool) -> f32 {
    let w = text_width(p, text, 10., true) + 15.;
    let r = rect(at, if left { 0. } else { -w }, -8.5, w, 17.);
    surface(p, r, 8., tint.gamma_multiply(0.12), NONE);
    label(p, r.center(), Align2::CENTER_CENTER, text, 10., true, tint);
    w
}

fn loader_row(
    ui: &Ui,
    r: Rect,
    id: impl std::hash::Hash,
    version: &str,
    current: bool,
    recommended: bool,
    active: bool,
) -> Response {
    let response = interact(ui, r, id);
    let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(r));
    surface(
        &p,
        r,
        7.,
        if active {
            C::from_rgb(32, 21, 72)
        } else {
            C::from_white_alpha(6)
        },
        if active {
            VIOLET
        } else if response.hovered() {
            LINE
        } else {
            NONE
        },
    );
    let mut end = r.right() - 10.;
    if active {
        let at = pos2(end - 5., r.center().y);
        p.line(
            [at + vec2(-4., 0.), at + vec2(-1., 3.), at + vec2(5., -4.)].to_vec(),
            Stroke::new(1.5, LAVENDER),
        );
        end -= 21.;
    }
    let start = r.left_center() + vec2(10., 0.);
    let reserve = if recommended { 83. } else { 0. } + if current { 53. } else { 0. };
    let shown = ellipsize(&p, version, 12., true, (end - start.x - reserve).max(28.));
    label(&p, start, Align2::LEFT_CENTER, &shown, 12., true, WHITE);
    let mut at = start + vec2(text_width(&p, &shown, 12., true) + 6., 0.);
    if recommended && at.x + 78. <= end {
        at.x += status_badge(&p, at, "Recomendado", C::from_rgb(74, 222, 128), true) + 4.;
    }
    if current && at.x + 48. <= end {
        status_badge(&p, at, "Actual", AMBER, true);
    }
    response
}

fn list_row_at(
    ui: &Ui,
    r: Rect,
    id: impl std::hash::Hash,
    title: &str,
    info: &str,
    active: bool,
) -> Response {
    let response = interact(ui, r, id);
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            ui.is_enabled(),
            active,
            title,
        )
    });
    let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(r));
    if active || response.hovered() {
        surface(
            &p,
            r,
            7.,
            C::from_rgb(27, 18, 63),
            if active { VIOLET } else { LINE },
        );
    } else {
        p.rect_filled(r, 7., C::from_white_alpha(8));
    }
    let text = p.with_clip_rect(Rect::from_min_max(
        r.min + vec2(7., 0.),
        r.max - vec2(if active { 20. } else { 7. }, 0.),
    ));
    let y = if info.is_empty() {
        r.center().y
    } else {
        r.top() + r.height() * 0.29
    };
    label(
        &text,
        pos2(r.left() + 8., y),
        Align2::LEFT_CENTER,
        title,
        12.,
        true,
        WHITE,
    );
    if !info.is_empty() {
        label(
            &text,
            pos2(r.left() + 8., r.top() + r.height() * 0.74),
            Align2::LEFT_CENTER,
            info,
            10.5,
            false,
            MUTED,
        );
    }
    if active {
        let center = r.right_center() - vec2(11., 0.);
        p.line_segment(
            [center + vec2(-4., 0.), center + vec2(-1., 3.)],
            Stroke::new(1.7, LAVENDER),
        );
        p.line_segment(
            [center + vec2(-1., 3.), center + vec2(4., -3.)],
            Stroke::new(1.7, LAVENDER),
        );
    }
    response
}
fn label(p: &Painter, at: Pos2, align: Align2, s: &str, size: f32, bold: bool, color: C) {
    p.text(
        at,
        align,
        s,
        FontId::new(
            size,
            if bold {
                FontFamily::Name("ika-semibold".into())
            } else {
                FontFamily::Proportional
            },
        ),
        color,
    );
}

fn paint_version_lens(p: &Painter, lens: Rect) {
    if !lens.is_positive() {
        return;
    }
    let radius = 8.0_f32.min(lens.width() * 0.5).min(lens.height() * 0.5);
    // Subtle outer box-shadow matching CSS `box-shadow: 0 0 16px rgba(168, 85, 247, 0.10)`.
    p.add(
        egui::epaint::RectShape::filled(
            lens.expand(6.),
            radius + 6.,
            C::from_rgba_unmultiplied(168, 85, 247, 14),
        )
        .with_blur_width(14.),
    );

    // Rounded pill horizontal gradient: #100c23 at left/right ends -> #29184b at center.
    let mid = lens.center();
    let half_w = (lens.width() * 0.5).max(1.0);
    let edge_fill = C::from_rgb(16, 12, 35);
    let center_fill = C::from_rgb(41, 24, 75);
    let color_at = |x: f32| {
        let t = (1.0 - (x - mid.x).abs() / half_w).clamp(0.0, 1.0);
        edge_fill.lerp_to_gamma(center_fill, t.powf(1.8))
    };
    let fill_r = (radius - 0.4_f32).max(0.0);
    let fill_rect = lens.shrink(0.4);
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(mid, color_at(mid.x));
    let corners = [
        (pos2(fill_rect.right() - fill_r, fill_rect.bottom() - fill_r), 0.0_f32),
        (pos2(fill_rect.left() + fill_r, fill_rect.bottom() - fill_r), std::f32::consts::FRAC_PI_2),
        (pos2(fill_rect.left() + fill_r, fill_rect.top() + fill_r), std::f32::consts::PI),
        (pos2(fill_rect.right() - fill_r, fill_rect.top() + fill_r), 3.0 * std::f32::consts::FRAC_PI_2),
    ];
    const STEPS: usize = 24;
    for (c, start) in corners {
        for s in 0..=STEPS {
            let a = start + (s as f32 / STEPS as f32) * std::f32::consts::FRAC_PI_2;
            let pt = c + vec2(a.cos(), a.sin()) * fill_r;
            mesh.colored_vertex(pt, color_at(pt.x));
        }
    }
    let ring_count = (mesh.vertices.len() - 1) as u32;
    for k in 0..ring_count {
        let next = if k + 1 < ring_count { k + 2 } else { 1 };
        mesh.add_triangle(0, k + 1, next);
    }
    p.add(egui::Shape::mesh(mesh));

    // Legacy lens border: exact legacy top & bottom purple colors curving across the 8px corners with AA feathering.
    let half_h = (lens.height() * 0.5).max(1.0);
    let corner_start = ((half_h - radius) / half_h).clamp(0.0, 0.95);
    windows_ui::window_frame(p, lens, radius, C::TRANSPARENT, 1.0, |pos| {
        let top_bottom =
            (((pos.y - mid.y).abs() / half_h - corner_start) / (1.0 - corner_start)).clamp(0.0, 1.0);
        let center_falloff = (1.0 - (pos.x - mid.x).abs() / half_w).clamp(0.0, 1.0);
        let base = C::from_rgb(70, 37, 110).lerp_to_gamma(C::from_rgb(88, 46, 134), center_falloff);
        C::from_rgba_unmultiplied(base.r(), base.g(), base.b(), (255.0 * top_bottom).round() as u8)
    });
}

fn paint_version_glow(p: &Painter, at: Pos2, text: &str, size: f32, strength: f32, fade: f32) {
    let mut job = egui::text::LayoutJob::default();
    job.append(
        text,
        0.,
        egui::TextFormat {
            font_id: FontId::new(size, FontFamily::Name("ika-heavy".into())),
            color: C::WHITE,
            extra_letter_spacing: 0.4,
            ..Default::default()
        },
    );
    let galley = p.layout_job(job);
    let top_left = Align2::CENTER_CENTER.anchor_size(at, galley.size()).min;
    let bloom_strength = (strength * fade).clamp(0., 1.);
    // Multi-ring smooth radial bloom centered behind the text so the glow fills the lens height and stays within the text width.
    let center = top_left + galley.size() * 0.5;
    let rx = galley.size().x * 0.56 + 6.;
    let ry = 38.;
    const SEGS: usize = 32;
    let rings: [(f32, f32); 4] = [(0.24, 0.74), (0.50, 0.38), (0.78, 0.12), (1.0, 0.0)];
    let mut glow_mesh = egui::Mesh::default();
    glow_mesh.colored_vertex(
        center,
        C::from_rgba_unmultiplied(168, 85, 247, (88. * bloom_strength) as u8),
    );
    for (frac, weight) in rings {
        let col = C::from_rgba_unmultiplied(168, 85, 247, (88. * weight * bloom_strength) as u8);
        for s in 0..SEGS {
            let a = s as f32 * std::f32::consts::TAU / SEGS as f32;
            let pt = center + vec2(a.cos() * rx * frac, a.sin() * ry * frac);
            glow_mesh.colored_vertex(pt, col);
        }
    }
    for s in 0..SEGS {
        let next = (s + 1) % SEGS;
        glow_mesh.add_triangle(0, 1 + s as u32, 1 + next as u32);
    }
    for r in 0..rings.len() - 1 {
        let base0 = 1 + (r * SEGS) as u32;
        let base1 = 1 + ((r + 1) * SEGS) as u32;
        for s in 0..SEGS {
            let next = ((s + 1) % SEGS) as u32;
            let s = s as u32;
            glow_mesh.add_triangle(base0 + s, base1 + s, base1 + next);
            glow_mesh.add_triangle(base0 + s, base1 + next, base0 + next);
        }
    }
    p.add(egui::Shape::mesh(glow_mesh));

    // Soft diffused text-shadow around digits without a sharp outline.
    for n in 0..12 {
        let angle = n as f32 * std::f32::consts::TAU / 12.;
        let offset = vec2(angle.cos(), angle.sin());
        for (radius, alpha) in [(1.6, 22.), (3.2, 13.), (5.0, 6.)] {
            let color = C::from_rgba_unmultiplied(168, 85, 247, (alpha * bloom_strength) as u8);
            p.galley_with_override_text_color(top_left + offset * radius, galley.clone(), color);
        }
    }
    p.galley_with_override_text_color(top_left, galley, C::WHITE.gamma_multiply(fade));
}

fn gradient_rect(p: &Painter, r: Rect, colors: [C; 4]) {
    if !r.is_positive() {
        return;
    }
    let mut mesh = egui::Mesh::default();
    for (pos, color) in [
        r.left_top(),
        r.right_top(),
        r.right_bottom(),
        r.left_bottom(),
    ]
    .into_iter()
    .zip(colors)
    {
        mesh.colored_vertex(pos, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    p.add(egui::Shape::mesh(mesh));
}

fn horizontal_gradient(p: &Painter, rect: Rect, left: C, right: C) {
    gradient_rect(p, rect, [left, right, right, left]);
}

fn text_width(p: &Painter, s: &str, size: f32, bold: bool) -> f32 {
    let family = if bold {
        FontFamily::Name("ika-semibold".into())
    } else {
        FontFamily::Proportional
    };
    p.layout_no_wrap(s.into(), FontId::new(size, family), WHITE)
        .size()
        .x
}

fn ellipsize(p: &Painter, text: &str, size: f32, bold: bool, width: f32) -> String {
    if text_width(p, text, size, bold) <= width {
        return text.into();
    }
    let mut ends = text.char_indices().map(|(i, _)| i).collect::<Vec<_>>();
    let i =
        ends.partition_point(|&i| text_width(p, &format!("{}…", &text[..i]), size, bold) <= width);
    let end = ends.get(i.saturating_sub(1)).copied().unwrap_or(0);
    ends.clear();
    format!("{}…", &text[..end])
}

fn compact_count(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.)
    } else {
        n.to_string()
    }
}

fn diff_chip(p: &Painter, at: Pos2, right: bool, width: f32, current: &str, new: Option<&str>) {
    let Some(new) = new.filter(|new| *new != current) else {
        return;
    };
    let text = format!("{current}  →  {new}");
    let text = ellipsize(p, &text, 10.5, true, width - 16.);
    let w = text_width(p, &text, 10.5, true) + 16.;
    let r = rect(at, if right { -w } else { 0. }, -9.5, w, 19.);
    surface(p, r, 9., AMBER, AMBER);
    label(
        p,
        r.center(),
        Align2::CENTER_CENTER,
        &text,
        10.5,
        true,
        C::from_rgb(28, 20, 5),
    );
}

fn paint_boost_info(
    ui: &Ui,
    modal: Rect,
    boost_r: Rect,
    info_r: Rect,
    draft: &Draft,
    anim: f32,
) -> Rect {
    let mut p_owned = ui.painter().clone();
    p_owned.multiply_opacity(anim);
    let p = &p_owned;
    let w = 368_f32.min(modal.width() - 36.);
    let inner_w = w - 28.;
    let body_font = FontId::new(11.8, FontFamily::Proportional);
    let bullets = [
        "• Acelera la carga de instancias con mods sin añadir nada a tu carpeta mods.",
        "• Guarda en caché las clases parcheadas por Forge/Mixin, escanea mods en paralelo y mantiene el hilo de carga activo.",
        "• En Forge 1.20.1 usa Java Temurin 25 automáticamente (si el Java está en automático).",
        "• Al cerrar Minecraft actualiza la caché en segundo plano si cambiaron mods o configs.",
    ];
    let galleys: Vec<_> = bullets
        .iter()
        .map(|b| p.layout((*b).into(), body_font.clone(), C::from_rgb(208, 216, 232), inner_w))
        .collect();
    let status_text = if !draft.boost_supported() {
        format!(
            "Loader actual: {}. IkaBoost solo funciona con Forge y NeoForge.",
            draft.loader
        )
    } else if draft.boost_active() {
        "Activo para esta instancia.".to_owned()
    } else {
        "Desactivado para esta instancia.".to_owned()
    };
    let status_color = if !draft.boost_supported() {
        AMBER
    } else if draft.boost_active() {
        CYAN
    } else {
        MUTED
    };
    let status_galley = p.layout(
        status_text,
        FontId::new(11.5, FontFamily::Name("ika-semibold".into())),
        status_color,
        inner_w,
    );

    let body_h: f32 = galleys.iter().map(|g| g.size().y + 5.).sum();
    let h = 42. + body_h + 8. + status_galley.size().y + 14.;
    let ease = 1.0 - (1.0 - anim).powi(3);
    let x = (info_r.center().x - w * 0.5).clamp(modal.left() + 18., modal.right() - 18. - w);
    let y = (boost_r.top() - 10. - h).max(modal.top() + 18.) + (1.0 - ease) * 8.0;
    let pop = Rect::from_min_size(pos2(x, y), vec2(w, h));

    windows_ui::shadow(p, pop, 12., 16);
    surface(p, pop, 12., C::from_rgb(10, 10, 30), CYAN.gamma_multiply(0.55));

    // Title row
    label(
        p,
        pop.min + vec2(14., 21.),
        Align2::LEFT_CENTER,
        "IkaBoost",
        14.,
        true,
        WHITE,
    );
    let badge_txt = "Forge · NeoForge";
    let badge_w = text_width(p, badge_txt, 10.5, true) + 14.;
    let badge = Rect::from_min_size(
        pos2(pop.right() - 14. - badge_w, pop.top() + 11.),
        vec2(badge_w, 20.),
    );
    surface(
        p,
        badge,
        10.,
        C::from_rgba_unmultiplied(6, 243, 232, 24),
        CYAN.gamma_multiply(0.45),
    );
    label(p, badge.center(), Align2::CENTER_CENTER, badge_txt, 10.5, true, CYAN);

    // Bullet list
    let mut cy = pop.top() + 40.;
    for g in galleys {
        let gh = g.size().y;
        p.galley(pos2(pop.left() + 14., cy), g, C::from_rgb(208, 216, 232));
        cy += gh + 5.;
    }

    // Divider + status line
    cy += 2.;
    p.hline(
        (pop.left() + 14.)..=(pop.right() - 14.),
        cy,
        Stroke::new(1., C::from_white_alpha(22)),
    );
    p.galley(pos2(pop.left() + 14., cy + 7.), status_galley, status_color);

    // Pointer triangle towards the "i" button
    let tip_x = info_r.center().x.clamp(pop.left() + 18., pop.right() - 18.);
    let base_y = pop.bottom() - 0.5;
    p.add(egui::Shape::convex_polygon(
        vec![
            pos2(tip_x - 6., base_y),
            pos2(tip_x + 6., base_y),
            pos2(tip_x, base_y + 6.),
        ],
        C::from_rgb(10, 10, 30),
        Stroke::NONE,
    ));
    p.line_segment(
        [pos2(tip_x - 6., base_y), pos2(tip_x, base_y + 6.)],
        Stroke::new(1., CYAN.gamma_multiply(0.55)),
    );
    p.line_segment(
        [pos2(tip_x, base_y + 6.), pos2(tip_x + 6., base_y)],
        Stroke::new(1., CYAN.gamma_multiply(0.55)),
    );
    pop
}

fn changed_outline(p: &Painter, r: Rect, radius: f32, active: bool) {
    if active {
        p.rect_stroke(
            r,
            radius,
            Stroke::new(1., AMBER.gamma_multiply(0.75)),
            StrokeKind::Inside,
        );
    }
}

fn magnifier(p: &Painter, center: Pos2) {
    magnifier_tinted(p, center, DIM);
}

fn magnifier_tinted(p: &Painter, center: Pos2, color: C) {
    crate::search_icon::draw(p, center, 13., color);
}

fn form_submit(ui: &Ui, r: Rect, text: &str, edit: bool, enabled: bool) -> Response {
    let response = ui
        .interact(
            r,
            ui.id().with("save"),
            if enabled {
                Sense::click()
            } else {
                Sense::hover()
            },
        )
        .on_hover_cursor(if enabled {
            egui::CursorIcon::Default
        } else {
            egui::CursorIcon::NotAllowed
        });
    let fill = match (edit, enabled, response.hovered()) {
        (_, false, _) => C::from_rgb(38, 26, 75),
        (true, true, true) => C::from_rgb(88, 32, 255),
        (true, true, false) => C::from_rgb(75, 21, 242),
        (false, true, true) => C::from_rgb(117, 56, 255),
        (false, true, false) => C::from_rgb(101, 37, 255),
    };
    ui.painter().rect_filled(r, 14., fill);
    label(
        ui.painter(),
        r.center(),
        Align2::CENTER_CENTER,
        text,
        13.5,
        true,
        if enabled { WHITE } else { MUTED },
    );
    response
}

fn surface(p: &Painter, r: Rect, radius: f32, fill: C, line: C) {
    if r.is_positive() {
        p.rect(r, radius, fill, Stroke::new(1., line), StrokeKind::Inside);
    }
}
fn interact(ui: &Ui, r: Rect, id: impl std::hash::Hash) -> Response {
    ui.interact(r, ui.id().with(id), Sense::click())
}
fn input(
    ui: &mut Ui,
    r: Rect,
    id: &'static str,
    text: &mut String,
    hint: &str,
    size: f32,
    limit: usize,
    frame: bool,
    enabled: bool,
) -> Response {
    if frame {
        surface(ui.painter(), r, 10., FIELD, LINE);
    }
    ui.put(
        r.shrink2(vec2(if frame { 13. } else { 0. }, 3.)),
        egui::TextEdit::singleline(text)
            .id_salt(id)
            .font(FontId::proportional(size))
            .hint_text(hint)
            .text_color(WHITE)
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::ZERO)
            .char_limit(limit)
            .interactive(enabled),
    )
}
fn close_button(ui: &Ui, r: Rect) -> bool {
    let a = interact(ui, r, "close");
    let p = ui.painter();
    if a.hovered() {
        p.rect_filled(r.shrink(4.), 7., C::from_rgba_unmultiplied(225, 37, 90, 82));
    }
    for s in [-1., 1.] {
        let d = vec2(5.5, 5.5 * s);
        p.line_segment(
            [r.center() - d, r.center() + d],
            Stroke::new(1.6, if a.hovered() { WHITE } else { MUTED }),
        );
    }
    a.clicked()
}
fn button(ui: &Ui, r: Rect, id: &str, title: &str, accent: bool, enabled: bool) -> Response {
    let res = if enabled {
        interact(ui, r, id)
    } else {
        ui.interact(r, ui.id().with(id), Sense::hover())
    };
    let color = if !enabled {
        DIM
    } else if accent || res.hovered() {
        WHITE
    } else {
        MUTED
    };
    let p = ui.painter();
    if accent {
        let fill = if !enabled {
            C::from_rgb(30, 18, 66)
        } else if res.hovered() {
            C::from_rgb(103, 35, 255)
        } else {
            C::from_rgb(73, 18, 237)
        };
        p.rect_filled(r, 14., fill);
    } else if res.hovered() && enabled {
        p.rect_filled(r, 10., C::from_white_alpha(10));
    }
    label(
        p,
        r.center(),
        Align2::CENTER_CENTER,
        title,
        13.5,
        true,
        color,
    );
    res
}
fn small_button(ui: &Ui, r: Rect, id: impl std::hash::Hash, title: &str, active: bool) -> Response {
    let response = interact(ui, r, id);
    let p = ui.painter().with_clip_rect(r);
    if active || response.hovered() {
        surface(
            &p,
            r,
            8.,
            C::from_rgb(27, 18, 63),
            if active { VIOLET } else { LINE },
        );
    } else {
        p.rect_filled(r, 8., C::from_white_alpha(7));
    }
    label(
        &p,
        r.center(),
        Align2::CENTER_CENTER,
        title,
        12.,
        true,
        if active || response.hovered() {
            WHITE
        } else {
            MUTED
        },
    );
    response
}
fn tag(p: &Painter, xy: Pos2, s: &str, size: f32) {
    let galley = p.layout_no_wrap(
        s.into(),
        FontId::new(size, FontFamily::Name("ika-semibold".into())),
        LAVENDER,
    );
    let r = Rect::from_min_size(xy, galley.size() + vec2(19., 7.));
    p.rect_filled(r, 11., C::from_rgb(34, 25, 67));
    p.galley(r.min + vec2(9., 3.), galley, LAVENDER);
}
fn pill_galley(p: &Painter, text: &str, size: f32, tint: C) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    job.append(
        text,
        0.,
        egui::TextFormat {
            font_id: FontId::new(size, FontFamily::Name("ika-semibold".into())),
            color: tint,
            extra_letter_spacing: 0.5,
            ..Default::default()
        },
    );
    p.layout_job(job)
}

fn mix_srgb(a: [u8; 3], b: [u8; 3], t: f32) -> C {
    let t = t.clamp(0., 1.);
    let ch = |i| (f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * t).round() as u8;
    C::from_rgb(ch(0), ch(1), ch(2))
}

fn pill_stroke_color(cyan: bool, x: f32, left: f32, elapsed: Duration) -> [u8; 3] {
    // Matches legacy `#createInstPillGradCyan` (260px, 4.2s) and `#sharePillGradPurple` (240px, 4.2s).
    const CYAN_STOPS: &[(f32, [u8; 3])] = &[
        (0.00, [7, 101, 115]),
        (0.18, [0, 168, 181]),
        (0.36, [0, 240, 230]),
        (0.50, [126, 252, 246]),
        (0.64, [0, 229, 223]),
        (0.82, [8, 145, 178]),
        (1.00, [7, 101, 115]),
    ];
    const PURPLE_STOPS: &[(f32, [u8; 3])] = &[
        (0.00, [53, 40, 130]),
        (0.18, [91, 33, 182]),
        (0.35, [168, 85, 247]),
        (0.48, [216, 180, 254]),
        (0.60, [147, 51, 234]),
        (0.78, [67, 56, 202]),
        (1.00, [53, 40, 130]),
    ];
    let (period, stops) = if cyan { (260.0_f32, CYAN_STOPS) } else { (240.0_f32, PURPLE_STOPS) };
    let shift = (elapsed.as_secs_f64().rem_euclid(4.2) / 4.2) as f32 * period;
    let u = (x - left + shift).rem_euclid(period) / period;
    for pair in stops.windows(2) {
        let (p0, c0) = pair[0];
        let (p1, c1) = pair[1];
        if u <= p1 {
            let t = ((u - p0) / (p1 - p0).max(1e-5)).clamp(0., 1.);
            return [
                (f32::from(c0[0]) + (f32::from(c1[0]) - f32::from(c0[0])) * t).round() as u8,
                (f32::from(c0[1]) + (f32::from(c1[1]) - f32::from(c0[1])) * t).round() as u8,
                (f32::from(c0[2]) + (f32::from(c1[2]) - f32::from(c0[2])) * t).round() as u8,
            ];
        }
    }
    stops[0].1
}

fn paint_pill_inset_glow(
    p: &Painter,
    r: Rect,
    radius: f32,
    cyan: bool,
    elapsed: Duration,
) {
    // Matches CSS `box-shadow: inset 0 0 16px ...` + inner `filter="url(#hairlineNeonGlow)"` bloom,
    // staying strictly inside `d < radius` so rounded corners never invert or crease.
    let radius = radius.min(0.5 * r.width().min(r.height()));
    let max_d = (radius - 0.35).max(0.5);
    let corner_box = r.shrink(radius);
    let scale = p.ctx().layer_transform_to_global(p.layer_id()).map_or(1., |t| t.scaling);
    let px = p.ctx().pixels_per_point() * scale;
    let steps = (radius * px * 0.65).ceil().clamp(10., 40.) as u32;
    let depths: [f32; 5] = [0.6, 1.5, 2.8, 4.8, max_d];
    let (inset_rgb, inset_alpha, bloom_mult) = if cyan {
        ([0u8, 240, 230], 0.08_f32, 0.16_f32)
    } else {
        ([139u8, 92, 246], 0.07_f32, 0.13_f32)
    };
    let corners = [
        (corner_box.right_top(), -90.0_f32),
        (corner_box.right_bottom(), 0.),
        (corner_box.left_bottom(), 90.),
        (corner_box.left_top(), 180.),
    ];
    let mut mesh = egui::Mesh::default();
    let mut push_column = |center: Pos2, unit: egui::Vec2| {
        let rim = center + unit * radius;
        let stroke = pill_stroke_color(cyan, rim.x, r.left(), elapsed);
        for (idx, &d) in depths.iter().enumerate() {
            let pos = center + unit * (radius - d);
            // Smooth exponential hairline bloom + subtle `inset` wash reaching 0 at inner ring.
            let fade = (1. - (d - depths[0]) / (max_d - depths[0]).max(0.5)).clamp(0., 1.);
            let bloom_w = bloom_mult * (-(d - depths[0]) * 1.1).exp() * fade;
            let wash_w = inset_alpha * fade * fade;
            let a = (bloom_w + wash_w).clamp(0., 0.32);
            let denom = (bloom_w + wash_w).max(1e-5);
            let mix_t = wash_w / denom;
            let rgb = [
                (f32::from(stroke[0]) * (1. - mix_t) + f32::from(inset_rgb[0]) * mix_t).round() as u8,
                (f32::from(stroke[1]) * (1. - mix_t) + f32::from(inset_rgb[1]) * mix_t).round() as u8,
                (f32::from(stroke[2]) * (1. - mix_t) + f32::from(inset_rgb[2]) * mix_t).round() as u8,
            ];
            let alpha = if idx + 1 == depths.len() { 0 } else { (a * 255.).round() as u8 };
            mesh.colored_vertex(pos, C::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], alpha));
        }
    };
    for (i, &(center, angle)) in corners.iter().enumerate() {
        for step in 0..=steps {
            let unit = egui::Vec2::angled((angle + 90. * step as f32 / steps as f32).to_radians());
            push_column(center, unit);
        }
        let (next, next_angle) = corners[(i + 1) % corners.len()];
        let spacing = (r.width() / 24.).clamp(2., 12.);
        let line = ((next - center).length() / spacing).ceil().max(1.) as u32;
        let unit = egui::Vec2::angled(next_angle.to_radians());
        for step in 1..line {
            let mid = center.lerp(next, step as f32 / line as f32);
            push_column(mid, unit);
        }
    }
    let cols = mesh.vertices.len() as u32 / 5;
    for i in 0..cols {
        let a = i * 5;
        let b = ((i + 1) % cols) * 5;
        for band in 0..4 {
            mesh.add_triangle(a + band, b + band, a + band + 1);
            mesh.add_triangle(a + band + 1, b + band, b + band + 1);
        }
    }
    p.add(egui::Shape::mesh(mesh));
}

fn neon_pill(
    p: &Painter,
    r: Rect,
    tint: C,
    text: &str,
    glyph: Option<(&Art, usize)>,
    size: f32,
    elapsed: Duration,
) {
    let galley = pill_galley(p, text, size, tint);
    let glow = (tint == CYAN).then(|| pill_galley(p, text, size, C::from_rgba_unmultiplied(6, 243, 232, 6)));
    neon_pill_galley(p, r, tint, &galley, glow.as_ref(), glyph, elapsed);
}

fn neon_pill_galley(
    p: &Painter,
    r: Rect,
    tint: C,
    galley: &std::sync::Arc<egui::Galley>,
    glow_galley: Option<&std::sync::Arc<egui::Galley>>,
    glyph: Option<(&Art, usize)>,
    elapsed: Duration,
) {
    if !r.is_positive() {
        return;
    }
    let cyan = tint == CYAN;
    let radius = if glyph.is_some() { 7. } else { 8. };
    // Legacy pill linear gradient composited over modal `#040416`.
    // For cyan accent pills, composite an accent-hue tint over `#040416` so themes
    // remap the interior fill to the active accent rather than falling back to surface.
    let inner_r = (radius - 0.4_f32).max(0.0);
    let perimeter = windows_ui::circular_rounded(p, r.shrink(0.4), inner_r, inner_r, inner_r, inner_r);
    let mut fill_mesh = egui::Mesh::default();
    let w = r.width().max(1.);
    if cyan {
        p.rect_filled(r.shrink(0.4), inner_r, C::from_rgb(4, 4, 22));
        let tint_at = |t: f32| {
            let g = (220.0 - 45.0 * t).round() as u8;
            let a = (42.0 - 18.0 * t).round() as u8;
            C::from_rgba_unmultiplied(0, g, 205, a)
        };
        fill_mesh.colored_vertex(r.center(), tint_at(0.5));
        for &pos in &perimeter {
            fill_mesh.colored_vertex(pos, tint_at(((pos.x - r.left()) / w).clamp(0.0, 1.0)));
        }
    } else {
        let (fill_l, fill_r) = ([26, 13, 61], [15, 12, 45]);
        fill_mesh.colored_vertex(r.center(), mix_srgb(fill_l, fill_r, 0.5));
        for &pos in &perimeter {
            let t = (pos.x - r.left()) / w;
            fill_mesh.colored_vertex(pos, mix_srgb(fill_l, fill_r, t));
        }
    }
    let count = perimeter.len() as u32;
    for i in 0..count {
        fill_mesh.add_triangle(0, 1 + i, 1 + (i + 1) % count);
    }
    p.add(egui::Shape::mesh(fill_mesh));
    paint_pill_inset_glow(p, r, radius, cyan, elapsed);
    // Crisp 1px animated SVG gradient hairline (`createInstPillGradCyan` / `sharePillGradPurple`).
    let core_w = if cyan { 1.0 } else { 0.95 };
    windows_ui::window_frame(p, r, radius, C::TRANSPARENT, core_w, |xy| {
        let [cr, cg, cb] = pill_stroke_color(cyan, xy.x, r.left(), elapsed);
        C::from_rgb(cr, cg, cb)
    });
    if let Some((art, i)) = glyph {
        art.symbol(p, i, r.left_center() + vec2(17., 0.), 15., tint);
    }
    let center = r.center() + vec2(if glyph.is_some() { 8. } else { 0. }, 0.);
    let text_pos = center - galley.size() * 0.5;
    if let Some(glow) = glow_galley {
        // Soft `text-shadow: 0 0 10px rgba(6, 243, 232, 0.28)` halo using translucent galley color.
        let glow_color = C::from_rgba_unmultiplied(6, 243, 232, 6);
        for i in 0..8 {
            let angle = (i as f32) * std::f32::consts::TAU / 8.0;
            let off = egui::Vec2::angled(angle) * 2.0;
            p.galley(text_pos + off, glow.clone(), glow_color);
        }
    }
    p.galley(text_pos, galley.clone(), tint);
}
fn image_fill(p: &Painter, tex: &TextureHandle, r: Rect, radius: f32) {
    image_crop(p, tex, r, [radius; 4], 1.);
}

fn instance_icon(
    p: &Painter,
    icon: Rect,
    texture: Option<&TextureHandle>,
    art: &Art,
    elapsed: Duration,
    hover: f32,
    reduced_motion: bool,
) {
    let lift = if reduced_motion { 0. } else { hover };
    let icon = icon.expand(1.25 * lift).translate(vec2(0., -2. * lift));
    if hover > 0. {
        let color = C::from_rgba_unmultiplied(168, 85, 247, (53. * hover).round() as u8);
        p.add(egui::epaint::Shadow { offset: [0, 0], blur: 22, spread: 0, color }.as_shape(icon, 10.));
    }
    p.image(art.icon_plate.id(), icon.expand(0.32 * icon.width()), UV, C::WHITE);
    // Rotate the same gradient as the collection SVG around the icon center.
    let rotation = (-139. + elapsed.as_secs_f64().rem_euclid(10.) * 36.) as f32;
    let axis = egui::Vec2::angled(rotation.to_radians());
    windows_ui::window_frame(p, icon, 10., C::TRANSPARENT, 1.8, |point| {
        const RAMP: &[u8; 256 * 3] = include_bytes!("instance-icon-stroke.rgb");
        let t = (0.5 + (point - icon.center()).dot(axis) / icon.width()).clamp(0., 1.) * 255.;
        let i = t as usize;
        let color = |channel| {
            let a = f32::from(RAMP[i * 3 + channel]);
            let b = f32::from(RAMP[(i + 1).min(255) * 3 + channel]);
            (a + (b - a) * t.fract()).round() as u8
        };
        C::from_rgb(color(0), color(1), color(2))
    });
    if let Some(texture) = texture {
        // WebView uses a 38px slot with object-fit: contain and pixelated sampling.
        let size = texture.size_vec2();
        let slot = 38. * (1. + 0.08 * lift);
        let image = Rect::from_center_size(icon.center(), size * (slot / size.x.max(size.y)));
        p.image(texture.id(), image, UV, C::WHITE);
    }
    if hover > 0. {
        p.rect_filled(icon.shrink(1.8), 8., C::from_black_alpha((115. * hover).round() as u8));
        art.control(p, 9, icon.center(), 18., C::WHITE.gamma_multiply(hover));
    }
}

fn image_crop(p: &Painter, tex: &TextureHandle, r: Rect, [tl, tr, br, bl]: [f32; 4], zoom: f32) {
    let src = tex.size_vec2();
    let scale = (r.width() / src.x).max(r.height() / src.y) * zoom;
    let span = r.size() / (src * scale);
    let uv = Rect::from_center_size(pos2(0.5, 0.5), span);
    windows_ui::photo(
        p,
        tex.id(),
        r,
        uv,
        &windows_ui::rounded(r, tl, tr, br, bl),
        C::WHITE,
    );
}

fn gallery_image(
    p: &Painter,
    tex: &TextureHandle,
    stage: Rect,
    shift: f32,
    pan: [f32; 2],
    zoom: f32,
    opacity: f32,
) {
    if opacity <= 0. {
        return;
    }
    // The moving texture is sampled through the fixed rounded gallery window.
    let src = tex.size_vec2();
    let scale = (stage.width() / src.x).max(stage.height() / src.y) * zoom;
    let span = stage.size() / (src * scale);
    let visible = stage
        .translate(vec2(stage.width() * shift, 0.))
        .intersect(stage);
    let sample = stage.translate(vec2(stage.width() * shift, 0.));
    let max_px = (0.5 - span.x * 0.5).max(0.);
    let max_py = (0.5 - span.y * 0.5).max(0.);
    let uv = Rect::from_center_size(
        pos2(0.5 + pan[0].clamp(-max_px, max_px), 0.5 + pan[1].clamp(-max_py, max_py)),
        span,
    );
    windows_ui::photo(
        p,
        tex.id(),
        sample,
        uv,
        &windows_ui::rounded(
            visible,
            if shift <= 0. { 12. } else { 0. },
            if shift >= 0. { 12. } else { 0. },
            0.,
            0.,
        ),
        C::WHITE.gamma_multiply(opacity),
    );
}
fn icon_button(ui: &Ui, r: Rect, id: &str, _info: &str, art: &Art, atlas: usize) -> Response {
    let click = interact(ui, r, id);
    if click.hovered() {
        surface(ui.painter(), r, 7., FIELD, LINE);
    }
    art.control(
        ui.painter(),
        atlas,
        r.center(),
        16.,
        if click.hovered() { WHITE } else { MUTED },
    );
    click
}

fn system_memory() -> Option<u32> {
    use std::sync::OnceLock;
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    static MEMORY: OnceLock<Option<u32>> = OnceLock::new();
    *MEMORY.get_or_init(|| {
        let mut status = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
        Some(((status.ullTotalPhys / (512 * 1024 * 1024)) as u32 * 512).max(2048))
    })
}

fn ram_label(mb: u32) -> String {
    let n = mb / 1024;
    match mb % 1024 {
        0 => format!("{n} GB"),
        512 => format!("{n}.5 GB"),
        _ => format!("{mb} MB"),
    }
}

fn paint_slider(
    ui: &Ui,
    at: Pos2,
    w: f32,
    name: &str,
    id: &str,
    value: &mut u32,
    max: u32,
    busy: bool,
    end_mark: &str,
    middle_mark: &str,
    compact: bool,
) {
    let p = ui.painter().clone();
    label(
        &p,
        at + vec2(23., 11.),
        Align2::LEFT_CENTER,
        name,
        12.5,
        true,
        WHITE,
    );
    let text = ram_label(*value);
    tag(
        &p,
        at + vec2(w - (text.chars().count() as f32 * 7. + 19.), 0.),
        &text,
        13.5,
    );
    let r = rect(at, 7., if compact { 19. } else { 22. }, w - 14., 17.);
    let h = ui.interact(r, ui.id().with(id), Sense::click_and_drag());
    if !busy
        && (h.clicked() || h.dragged())
        && let Some(pointer) = h.interact_pointer_pos()
    {
        let percent = ((pointer.x - r.left()) / r.width()).clamp(0., 1.);
        *value = ((512. + percent * max.saturating_sub(512) as f32) / 512.).round() as u32 * 512;
        *value = (*value).clamp(512, max);
    }
    let middle = r.center().y;
    let pct = value.saturating_sub(512) as f32 / max.saturating_sub(512).max(1) as f32;
    let knob = pos2(egui::lerp(r.x_range(), pct.clamp(0., 1.)), middle);
    p.hline(
        r.x_range(),
        middle,
        Stroke::new(6., C::from_rgb(35, 35, 54)),
    );
    p.line_segment(
        [r.left_center(), knob],
        Stroke::new(6., C::from_rgb(167, 76, 240)),
    );
    p.circle_filled(knob, 8.5, VIOLET.gamma_multiply(0.25));
    p.circle(
        knob,
        6.3,
        WHITE,
        Stroke::new(1.8, C::from_rgb(174, 86, 251)),
    );
    label(
        &p,
        pos2(at.x, r.bottom() + if compact { 5. } else { 9. }),
        Align2::LEFT_CENTER,
        "512 MB",
        10.,
        false,
        DIM,
    );
    label(
        &p,
        pos2(at.x + w, r.bottom() + if compact { 5. } else { 9. }),
        Align2::RIGHT_CENTER,
        end_mark,
        10.,
        false,
        DIM,
    );
    if !middle_mark.is_empty() {
        label(
            &p,
            pos2(r.center().x, r.bottom() + if compact { 5. } else { 9. }),
            Align2::CENTER_CENTER,
            middle_mark,
            10.,
            false,
            DIM,
        );
    }
}

#[derive(Clone, Copy)]
enum Pick {
    Cover,
    Icon,
    Java,
}
fn pick_file(window: &Window, pick: Pick) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows::{
        Win32::UI::Controls::Dialogs::*,
        core::{PWSTR, w},
    };
    let owner = crate::titlebar::window_handle(window).ok()?;
    let mut path = vec![0u16; 32768];
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFile: PWSTR(path.as_mut_ptr()),
        nMaxFile: path.len() as u32,
        lpstrFilter: match pick {
            Pick::Java => w!("Java\0java.exe;javaw.exe\0\0"),
            _ => w!("Imágenes\0*.png;*.jpg;*.jpeg;*.webp;*.ico\0\0"),
        },
        lpstrTitle: match pick {
            Pick::Cover => w!("Cambiar portada"),
            Pick::Icon => w!("Cambiar icono"),
            Pick::Java => w!("Elegir ejecutable Java"),
        },
        Flags: OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST | OFN_EXPLORER | OFN_FILEMUSTEXIST,
        ..Default::default()
    };
    let accepted = unsafe { GetOpenFileNameW(&mut dialog) };
    accepted.as_bool().then(|| {
        PathBuf::from(std::ffi::OsString::from_wide(
            &path[..path.iter().position(|&c| c == 0).unwrap_or(0)],
        ))
    })
}
