#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemAction {
    Business,
    Car,
    Other,
}

#[derive(Debug, Clone)]
pub struct ShopItem {
    pub id: &'static str,
    pub name: &'static str,
    pub price: i64,
    pub cat: &'static str,
    pub action: ItemAction,
    pub income: i64,
    pub req_prestige: i64,
    pub desc: &'static str,
}

const fn biz(id: &'static str, name: &'static str, price: i64, income: i64) -> ShopItem {
    ShopItem {
        id,
        name,
        price,
        cat: "biz",
        action: ItemAction::Business,
        income,
        req_prestige: 0,
        desc: "",
    }
}

const fn biz_desc(
    id: &'static str,
    name: &'static str,
    price: i64,
    income: i64,
    desc: &'static str,
) -> ShopItem {
    ShopItem {
        id,
        name,
        price,
        cat: "biz",
        action: ItemAction::Business,
        income,
        req_prestige: 0,
        desc,
    }
}

const fn car(id: &'static str, name: &'static str, price: i64, income: i64) -> ShopItem {
    ShopItem {
        id,
        name,
        price,
        cat: "cars",
        action: ItemAction::Car,
        income,
        req_prestige: 0,
        desc: "",
    }
}

const fn car_desc(
    id: &'static str,
    name: &'static str,
    price: i64,
    income: i64,
    desc: &'static str,
) -> ShopItem {
    ShopItem {
        id,
        name,
        price,
        cat: "cars",
        action: ItemAction::Car,
        income,
        req_prestige: 0,
        desc,
    }
}

const fn prestige_item(
    id: &'static str,
    name: &'static str,
    price: i64,
    action: ItemAction,
    income: i64,
    req_prestige: i64,
    desc: &'static str,
) -> ShopItem {
    ShopItem {
        id,
        name,
        price,
        cat: "prestige",
        action,
        income,
        req_prestige,
        desc,
    }
}

const fn other(id: &'static str, name: &'static str, price: i64, cat: &'static str, desc: &'static str) -> ShopItem {
    ShopItem {
        id,
        name,
        price,
        cat,
        action: ItemAction::Other,
        income: 0,
        req_prestige: 0,
        desc,
    }
}

const fn dictor(id: &'static str, name: &'static str) -> ShopItem {
    ShopItem {
        id,
        name,
        price: 0,
        cat: "tayniy_baniy",
        action: ItemAction::Other,
        income: 0,
        req_prestige: 0,
        desc: "Диктор тайний баний (черный кролик 🖤🐇).",
    }
}

pub const ITEMS: &[ShopItem] = &[
    // БИЗНЕСЫ
    biz("семечки", "🌻 Продажа семечек", 500, 50),
    biz("газеты", "📰 Газетный киоск", 1_200, 120),
    biz("свип", "🧹 Услуги дворника", 2_500, 250),
    biz("пирожки", "🥐 Ларёк с пирожками", 4_500, 450),
    biz("цветы", "💐 Цветочный ларёк", 7_000, 700),
    biz("ларек", "🏣 Торговый ларёк", 10_000, 1_000),
    biz("шаурма", "🏪 Ларёк с шаурмой", 25_000, 2_500),
    biz("мойка", "🚿 Автомойка", 125_000, 12_500),
    biz("вендинг", "🍬 Вендинг", 200_000, 20_000),
    biz("кофейня", "☕️ Кофейня", 375_000, 37_500),
    biz("ресторан", "🍽 Ресторан", 750_000, 75_000),
    biz("отель", "🏨 Отель", 1_750_000, 175_000),
    biz("ферма", "🌽 Ферма", 3_000_000, 300_000),
    biz("кинотеатр", "🎬 Кинотеатр", 5_000_000, 450_000),
    biz("завод", "🏭 Завод", 6_250_000, 550_000),
    biz("салон", "🚙 Автосалон", 12_500_000, 1_000_000),
    biz("нефть", "🛢 Вышка", 20_000_000, 1_500_000),
    biz("банк", "🏦 Банк", 35_000_000, 2_200_000),
    biz("айти", "💻 IT-компания", 50_000_000, 3_000_000),
    biz("казино", "🎰 Казино", 70_000_000, 3_800_000),
    biz("стадион", "🏟 Стадион", 85_000_000, 4_500_000),
    biz("мегакорп", "🏢 Мегакорпорация", 100_000_000, 5_000_000),
    biz_desc("sec_bunker", "🛡 Подземный Бункер", 150_000_000, 6_000_000, "Полностью защищает от краж /steal!"),
    biz("звездные_врата", "🌌 Звёздные Врата", 160_000_000, 6_500_000),
    biz("сфера_дайсона", "☀️ Сфера Дайсона", 175_000_000, 7_000_000),
    biz_desc("квантовый_компьютер", "⚛️ Квантовый Вычислитель", 190_000_000, 7_500_000, "Генерирует профит на уровне квантовых вероятностей."),
    biz_desc("варп_станция", "🌌 Варп-Станция", 205_000_000, 8_000_000, "Межпространственная торговля ресурсами."),
    biz_desc("матрица_времени", "⏳ Хроно-Матрица", 220_000_000, 8_500_000, "Извлекает богатства из временных парадоксов."),
    biz_desc("космо_лифт", "🏗 Орбитальный Лифт", 230_000_000, 9_000_000, "Транспортировка руды с астероидных поясов."),
    biz_desc("фабрика_темной_материи", "🌌 Фабрика Тёмной Материи", 240_000_000, 9_500_000, "Производит самое дорогое вещество во вселенной."),
    biz_desc("галактический_банк", "🏦 Галактический Централ", 245_000_000, 10_000_000, "Центр галактических финансов."),
    biz_desc("абсолютный_абсолют", "👑 Финансовая Корпорация", 250_000_000, 12_000_000, "Вершина бизнеса до Престижа."),

    // МАШИНЫ
    car("самокат", "🛴 Электросамокат", 1_500, 50),
    car("велосипед", "🚲 Велосипед Аист", 3_000, 100),
    car("ока", "🚗 Ока", 5_000, 180),
    car("жигули", "🚗 ВАЗ-2106", 8_000, 300),
    car("москвич", "🚗 Москвич-412", 10_000, 400),
    car("лада", "🚗 Lada Priora", 12_500, 500),
    car("камри", "🚙 Toyota Camry", 37_500, 1_750),
    car("бмв", "🚕 BMW M5", 125_000, 5_000),
    car("гелик", "⬛️ Geländewagen", 300_000, 12_500),
    car("бугатти", "🏎 Bugatti Chiron", 1_250_000, 50_000),
    car("самолет", "🛩 Частный Jet", 12_500_000, 350_000),
    car("яхта", "🚢 Суперъяхта", 30_000_000, 800_000),
    car("круизер", "🛳 Лайнер", 50_000_000, 1_300_000),
    car("ракета", "🚀 Ракета Falcon 9", 75_000_000, 1_800_000),
    car_desc("kovcheg", "🌌 Ковчег", 100_000_000, 2_500_000, "Дает +20% к ежедневному бонусу!"),
    car_desc("гиперкар_аполлон", "🏎 Hypercar Apollo Intensa", 120_000_000, 3_000_000, "Ультра-редкий болид из углеволокна."),
    car_desc("грави_яхта", "🛸 Антигравитационная Яхта", 140_000_000, 3_500_000, "Парит над планетами на квантовой подушке."),
    car_desc("планетарный_дредноут", "⚛️ Планетарный Дредноут", 160_000_000, 4_000_000, "Пробивает астероидные поля и космический мусор."),
    car_desc("титан_крейсер", "🛸 Звёздный Дредноут «Титан»", 180_000_000, 4_500_000, "Флагманский корабль космического флота."),
    car_desc("гипер_гиперион", "🌌 Флагман «Гиперион»", 200_000_000, 5_000_000, "Колоссальный флагман с варп-двигателем."),
    car_desc("орбитальная_цитадель", "🏰 Орбитальная Цитадель", 220_000_000, 5_500_000, "Мобильная космическая крепость высшего класса."),
    car_desc("ковчег_миров", "🛸 Ковчег Вселенных", 250_000_000, 6_000_000, "Переносит целый мир между измерениями."),

    // ТОВАРЫ МАГАЗИНА ПРЕСТИЖА
    prestige_item("prestige_mine", "⚡️ Квантовый Майнер", 5_000_000, ItemAction::Business, 150_000, 1, "Бизнес Престижа I. Автоматический криптомайнинг."),
    prestige_item("prestige_kopter", "🚁 Дрон-Глайдер Престижа", 2_500_000, ItemAction::Car, 60_000, 1, "Транспорт Престижа I. Скоростной глайдер."),
    prestige_item("prestige_factory", "🤖 Завод Нанороботов", 25_000_000, ItemAction::Business, 500_000, 2, "Бизнес Престижа II. Автоматизированное нанопроизводство."),
    prestige_item("prestige_hypercar", "🏎 Плазменный Гиперкар", 15_000_000, ItemAction::Car, 250_000, 2, "Транспорт Престижа II. Разгон до околосветовой скорости."),
    prestige_item("prestige_tower", "🏙 Башня Синдиката", 100_000_000, ItemAction::Business, 1_500_000, 3, "Бизнес Престижа III. Международный финансовый хаб."),
    prestige_item("prestige_yacht", "🛥 Квантовая Суперъяхта", 50_000_000, ItemAction::Car, 700_000, 3, "Транспорт Престижа III. Роскошный корабль с силовым полем."),
    prestige_item("prestige_station", "🪐 Орбитальная База", 500_000_000, ItemAction::Business, 5_000_000, 4, "Бизнес Престижа IV. Добыча редких минералов."),
    prestige_item("prestige_shuttle", "🚀 Варп-Шаттл Hyperion", 250_000_000, ItemAction::Car, 2_500_000, 4, "Транспорт Престижа IV. Межпланетный флагман."),
    prestige_item("prestige_reactor", "🌌 Звёздный Реактор", 2_500_000_000, ItemAction::Business, 18_000_000, 5, "Бизнес Престижа V. Питается энергией сверхновых."),
    prestige_item("prestige_dreadnought", "🛸 Гравитационный Дредноут", 1_200_000_000, ItemAction::Car, 9_000_000, 5, "Транспорт Престижа V. Неуязвимый крейсер флота."),
    prestige_item("prestige_monolith", "👑 Вселенский Монолит", 10_000_000_000, ItemAction::Business, 50_000_000, 6, "Вершина могущества Престижа VI. 50M сыр./ч."),
    prestige_item("prestige_ark", "🌌 Ковчег Вечности", 5_000_000_000, ItemAction::Car, 25_000_000, 6, "Флагман Абсолюта Престижа VI. Межпространственный корабль."),

    // ПРОЧЕЕ
    other("вип", "💎 Статус VIP", 1_000_000, "other", ""),
    other("condom", "🎈 Презерватив", 340, "other", ""),
    other("lockpick", "🗝 Отмычка", 15_000, "other", "Увеличивает шанс кражи на +15% (одноразовая)."),
    other("mask", "🎭 Маска вора", 25_000, "other", "Снижает штраф при неудачной краже (одноразовая)."),
    other("medkit", "💊 Аптечка", 10_000, "other", "Полностью вылечивает все ЗППП. Использовать: /heal"),

    // УЮТНАЯ ОСЕНЬ (СЕЗОН 5)
    other("autumn_scarf", "🧣 Тёплый вязаный шарф", 5_000, "cozy", "Мягкий шерстяной шарф, согревает в ненастье."),
    other("autumn_sweater", "🦌 Свитер с оленями", 15_000, "cozy", "Уютный свитер с норвежскими узорами."),
    other("autumn_thermos", "☕ Термос с облепиховым чаем", 8_000, "cozy", "Всегда горячий и ароматный чай."),
    other("golden_leaf", "🍁 Золотой кленовый лист", 25_000, "cozy", "Редчайший осенний лист чистейшего золотого оттенка."),
    other("pumpkin_pie", "🥧 Домашний тыквенный пирог", 10_000, "cozy", "Свежеиспечённый с корицей и мускатом."),
    other("cozy_plaid", "🛋️ Шерстяной клетчатый плед", 50_000, "cozy", "Самый тёплый плед. Защищает от любой хандры."),

    // АНАЛОГОВЫЙ ХОРРОР (СЕЗОН 6)
    other("vhs_tape", "📼 Плёнка с помехами (VHS)", 6_000, "analog", "Магнитная лента со странной записью. Дает +15% к заработку на /work и /crime!"),
    other("vhs_player", "📼 Видеомагнитофон Panasonic", 18_000, "analog", "Японский 4-головочный видик. Дает +20% к заработку на /work и /crime!"),
    other("crt_tv", "📺 ЭЛТ-телевизор «Рубин-714»", 35_000, "analog", "Тяжёлый лампово-полупроводниковый кинескоп. Дает +25% к заработку на /work и /crime!"),
    other("anomaly_radio", "📻 Радиоприёмник аномалий", 60_000, "analog", "Ловит частоты вне гражданского диапазона. Дает +30% к заработку на /work и /crime!"),
    other("hi8_camera", "📹 Плёночная камера Hi8", 100_000, "analog", "Портативная аналоговая камера с ночным режимом. Дает +35% к заработку на /work и /crime!"),
    other("forbidden_tape", "📼 Запретная запись «НЕ СМОТРИ»", 250_000, "analog", "Запись неизвестного происхождения. Дает +50% к заработку на /work и /crime!"),

    // ДИКТОРЫ ТАЙНИЙ БАНИЙ (СЕЗОН 3)
    dictor("dictor_common", "обычный диктор тайний баний"),
    dictor("dictor_simple", "простой диктор тайний баний"),
    dictor("dictor_basic", "базовый диктор тайний баний"),
    dictor("dictor_uncommon", "необычный диктор тайний баний"),
    dictor("dictor_rare", "редкий диктор тайний баний"),
    dictor("dictor_epic", "эпический диктор тайний баний"),
    dictor("dictor_legendary", "легендарный диктор тайний баний"),
    dictor("dictor_mythic", "мифический диктор тайний баний"),
    dictor("dictor_cosmic", "космический диктор тайний баний"),
    dictor("dictor_divine", "божественный диктор тайний баний"),
    dictor("dictor_shadow", "теневой диктор тайний баний"),
    dictor("dictor_abyss", "диктор бездны тайний баний"),
    dictor("dictor_elder", "древний диктор тайний баний"),
    dictor("dictor_chaos", "диктор хаоса тайний баний"),
    dictor("dictor_void", "диктор пустоты тайний баний"),
    dictor("dictor_infinity", "бесконечный диктор тайний баний"),
    dictor("dictor_secret", "секретный диктор тайний баний"),
    dictor("dictor_emperor", "императорский диктор тайний баний"),
    dictor("dictor_ghost", "призрачный диктор тайний баний"),
    dictor("dictor_immortal", "бессмертный диктор тайний баний"),
    dictor("dictor_celestial", "небесный диктор тайний баний"),
    dictor("dictor_astral", "астральный диктор тайний баний"),
    dictor("dictor_quantum", "квантовый диктор тайний баний"),
    dictor("dictor_singularity", "сингулярный диктор тайний баний"),
    dictor("dictor_supernova", "сверхновый диктор тайний баний"),
    dictor("dictor_nebula", "туманный диктор тайний баний"),
    dictor("dictor_hyperion", "гиперионский диктор тайний баний"),
    dictor("dictor_chronos", "хронос-диктор тайний баний"),
    dictor("dictor_aether", "эфирный диктор тайний баний"),
    dictor("dictor_primordial", "первозданный диктор тайний баний"),
    dictor("dictor_supreme", "верховный диктор тайний баний"),
    dictor("dictor_archon", "архонтский диктор тайний баний"),
    dictor("dictor_seraph", "серафимский диктор тайний баний"),
    dictor("dictor_leviathan", "левиафанский диктор тайний баний"),
    dictor("dictor_phoenix", "феникс-диктор тайний баний"),
    dictor("dictor_titan", "титанический диктор тайний баний"),
    dictor("dictor_valkyrie", "валькирийский диктор тайний баний"),
    dictor("dictor_overlord", "владыка-диктор тайний баний"),
    dictor("dictor_omega", "омега-диктор тайний баний"),
    dictor("dictor_alpha", "альфа-диктор тайний баний"),
    dictor("dictor_multiverse", "мультивселенский диктор тайний баний"),
    dictor("dictor_transcendent", "трансцендентный диктор тайний баний"),
    dictor("dictor_omnipotent", "всемогущий диктор тайний баний"),
    dictor("dictor_absolute", "абсолютный диктор тайний баний"),
    dictor("dictor_infinity_plus", "сверхбесконечный диктор тайний баний"),
    dictor("dictor_dark_matter", "тёмноматериальный диктор тайний баний"),
    dictor("dictor_dark_energy", "тёмноэнергетический диктор тайний баний"),
    dictor("dictor_antimatter", "антиматериальный диктор тайний баний"),
    dictor("dictor_hyperdimensional", "гиперпространственный диктор тайний баний"),
    dictor("dictor_zenith", "зенитный диктор тайний баний"),
    dictor("dictor_apex", "апекс-диктор тайний баний"),
    dictor("dictor_genesis", "генезис-диктор тайний баний"),
    dictor("dictor_apocalypse", "апокалиптический диктор тайний баний"),
    dictor("dictor_ragnarok", "рагнарёк-диктор тайний баний"),
    dictor("dictor_valhalla", "вальхалла-диктор тайний баний"),
    dictor("dictor_olympus", "олимпский диктор тайний баний"),
    dictor("dictor_asgard", "асгардский диктор тайний баний"),
    dictor("dictor_eldritch", "иномировой диктор тайний баний"),
    dictor("dictor_cthulhu", "ктулхический диктор тайний баний"),
    dictor("dictor_solaris", "солярис-диктор тайний баний"),
    dictor("dictor_lunar", "лунный диктор тайний баний"),
    dictor("dictor_eclipse", "затменный диктор тайний баний"),
    dictor("dictor_supernatural", "сверхестественный диктор тайний баний"),
    dictor("dictor_boundless", "безграничный диктор тайний баний"),
    dictor("dictor_eternity", "вечность-диктор тайний баний"),
    dictor("dictor_creation", "созидательный диктор тайний баний"),
    dictor("dictor_destruction", "разрушительный диктор тайний баний"),
    dictor("dictor_sovereign", "суверенный диктор тайний баний"),
    dictor("dictor_godlike", "богоподобный диктор тайний баний"),
    dictor("dictor_antigravity", "антигравитационный диктор тайний баний"),
];

pub const MAX_BIZ_LEVEL: i64 = 5;
pub const CONFIRM_THRESHOLD: i64 = 1_000_000;
pub const SELL_RATIO: f64 = 0.75;

pub fn category_name(cat: &str) -> &'static str {
    match cat {
        "biz" => "Бизнесы",
        "cars" => "Машины",
        "other" => "Разное",
        "prestige" => "🌟 Престиж",
        "tayniy_baniy" => "🐰 Дикторы",
        "analog" => "📼 Аналоговый хоррор",
        _ => "?",
    }
}

pub const ITEM_ALIASES: &[(&str, &str)] = &[
    // Машины
    ("bmw", "бмв"), ("m5", "бмв"), ("бэха", "бмв"), ("бимер", "бмв"),
    ("gelik", "гелик"), ("гелендваген", "гелик"), ("g63", "гелик"), ("gwagen", "гелик"), ("gelandewagen", "гелик"),
    ("bugatti", "бугатти"), ("chiron", "бугатти"), ("широн", "бугатти"),
    ("camry", "камри"), ("камри3.5", "камри"), ("камри 3.5", "камри"), ("toyota", "камри"), ("тойота", "камри"),
    ("priora", "лада"), ("приора", "лада"), ("lada", "лада"),
    ("oka", "ока"), ("окушка", "ока"),
    ("жигули", "жигули"), ("ваз", "жигули"), ("ваз2106", "жигули"), ("vaz", "жигули"), ("шестерка", "жигули"), ("шестёрка", "жигули"),
    ("москвич", "москвич"), ("moskvich", "москвич"), ("412", "москвич"),
    ("самокат", "самокат"), ("scooter", "самокат"), ("электросамокат", "самокат"),
    ("велик", "велосипед"), ("велосипед", "велосипед"), ("bike", "велосипед"), ("аист", "велосипед"),
    ("самолет", "самолет"), ("самолёт", "самолет"), ("джет", "самолет"), ("jet", "самолет"), ("plane", "самолет"),
    ("яхта", "яхта"), ("yacht", "яхта"), ("суперъяхта", "яхта"),
    ("лайнер", "круизер"), ("круизер", "круизер"), ("liner", "круизер"), ("cruiser", "круизер"),
    ("ракета", "ракета"), ("rocket", "ракета"), ("falcon", "ракета"), ("falcon9", "ракета"),
    ("ковчег", "kovcheg"), ("ark", "kovcheg"), ("kovcheg", "kovcheg"),
    ("аполлон", "гиперкар_аполлон"), ("apollo", "гиперкар_аполлон"), ("hypercar", "гиперкар_аполлон"),
    ("грави_яхта", "грави_яхта"), ("гравияхта", "грави_яхта"), ("graviyacht", "грави_яхта"),
    ("дредноут", "планетарный_дредноут"), ("планетарный_дредноут", "планетарный_дредноут"), ("dreadnought", "планетарный_дредноут"),
    ("титан", "титан_крейсер"), ("титан_крейсер", "титан_крейсер"), ("titan", "титан_крейсер"),
    ("гиперион", "гипер_гиперион"), ("гипер_гиперион", "гипер_гиперион"), ("hyperion", "гипер_гиперион"),
    ("цитадель", "орбитальная_цитадель"), ("орбитальная_цитадель", "орбитальная_цитадель"), ("citadel", "орбитальная_цитадель"),
    ("ковчег_миров", "ковчег_миров"), ("ковчегмиров", "ковчег_миров"),
    // Бизнесы
    ("семечки", "семечки"), ("seeds", "семечки"),
    ("газеты", "газеты"), ("киоск", "газеты"), ("newspapers", "газеты"),
    ("дворник", "свип"), ("свип", "свип"), ("sweep", "свип"),
    ("пирожки", "пирожки"), ("ларёк с пирожками", "пирожки"), ("ларек с пирожками", "пирожки"), ("pies", "пирожки"),
    ("цветы", "цветы"), ("flowers", "цветы"),
    ("ларек", "ларек"), ("ларёк", "ларек"), ("kiosk", "ларек"),
    ("шаурма", "шаурма"), ("шаверма", "шаурма"), ("shawarma", "шаурма"),
    ("мойка", "мойка"), ("автомойка", "мойка"), ("carwash", "мойка"),
    ("вендинг", "вендинг"), ("vending", "вендинг"),
    ("кофейня", "кофейня"), ("кафе", "кофейня"), ("coffee", "кофейня"),
    ("ресторан", "ресторан"), ("рестик", "ресторан"), ("restaurant", "ресторан"),
    ("отель", "отель"), ("гостиница", "отель"), ("hotel", "отель"),
    ("ферма", "ферма"), ("farm", "ферма"),
    ("кинотеатр", "кинотеатр"), ("кино", "кинотеатр"), ("cinema", "кинотеатр"),
    ("завод", "завод"), ("фабрика", "завод"), ("factory", "завод"),
    ("салон", "салон"), ("автосалон", "салон"), ("autosalon", "салон"),
    ("нефть", "нефть"), ("вышка", "нефть"), ("нефтевышка", "нефть"), ("oil", "нефть"),
    ("банк", "банк"), ("bank", "банк"),
    ("айти", "айти"), ("it", "айти"), ("it_company", "айти"),
    ("казино", "казино"), ("casino", "казино"),
    ("стадион", "стадион"), ("stadium", "стадион"),
    ("мегакорп", "мегакорп"), ("корпорация", "мегакорп"), ("megacorp", "мегакорп"),
    ("бункер", "sec_bunker"), ("sec_bunker", "sec_bunker"), ("bunker", "sec_bunker"),
    ("врата", "звездные_врата"), ("звездные_врата", "звездные_врата"), ("звёздные_врата", "звездные_врата"), ("stargate", "звездные_врата"),
    ("дайсон", "сфера_дайсона"), ("сфера_дайсона", "сфера_дайсона"), ("сферадайсона", "сфера_дайсона"), ("dyson", "сфера_дайсона"),
    ("квантовый_компьютер", "квантовый_компьютер"), ("квант", "квантовый_компьютер"), ("quantum", "квантовый_компьютер"),
    ("варп", "варп_станция"), ("варп_станция", "варп_станция"), ("warp", "варп_станция"),
    ("матрица", "матрица_времени"), ("матрица_времени", "матрица_времени"), ("хроно", "матрица_времени"), ("matrix", "матрица_времени"),
    ("лифт", "космо_лифт"), ("космо_лифт", "космо_лифт"), ("космолифт", "космо_лифт"), ("elevator", "космо_лифт"),
    ("темная_материя", "фабрика_темной_материи"), ("тёмная_материя", "фабрика_темной_материи"), ("фабрика_темной_материи", "фабрика_темной_материи"), ("dark_matter", "фабрика_темной_материи"),
    ("галактический_банк", "галактический_банк"), ("галактический", "галактический_банк"), ("галактика", "галактический_банк"),
    ("абсолютный_абсолют", "абсолютный_абсолют"), ("абсолют", "абсолютный_абсолют"),
    // Прочее
    ("вип", "вип"), ("vip", "вип"), ("статус вип", "вип"),
    ("презерватив", "condom"), ("condom", "condom"), ("гондон", "condom"), ("гандон", "condom"),
    ("отмычка", "lockpick"), ("lockpick", "lockpick"), ("отмычки", "lockpick"),
    ("маска", "mask"), ("маска вора", "mask"), ("mask", "mask"),
    ("аптечка", "medkit"), ("medkit", "medkit"), ("лекарство", "medkit"), ("хил", "medkit"), ("аптека", "medkit"),
    // Престиж
    ("майнер", "prestige_mine"), ("квантовый майнер", "prestige_mine"), ("prestige_mine", "prestige_mine"),
    ("глайдер", "prestige_kopter"), ("дрон", "prestige_kopter"), ("prestige_kopter", "prestige_kopter"),
    ("нанороботы", "prestige_factory"), ("завод нанороботов", "prestige_factory"), ("prestige_factory", "prestige_factory"),
    ("плазменный гиперкар", "prestige_hypercar"), ("prestige_hypercar", "prestige_hypercar"),
    ("башня", "prestige_tower"), ("башня синдиката", "prestige_tower"), ("prestige_tower", "prestige_tower"),
    ("квантовая суперъяхта", "prestige_yacht"), ("prestige_yacht", "prestige_yacht"),
    ("орбитальная база", "prestige_station"), ("prestige_station", "prestige_station"),
    ("шаттл", "prestige_shuttle"), ("prestige_shuttle", "prestige_shuttle"),
    ("звездный реактор", "prestige_reactor"), ("звёздный реактор", "prestige_reactor"), ("prestige_reactor", "prestige_reactor"),
    ("гравитационный дредноут", "prestige_dreadnought"), ("prestige_dreadnought", "prestige_dreadnought"),
    ("монолит", "prestige_monolith"), ("вселенский монолит", "prestige_monolith"), ("prestige_monolith", "prestige_monolith"),
    ("ковчег вечности", "prestige_ark"), ("prestige_ark", "prestige_ark"),
    // Аналоговый хоррор
    ("кассета", "vhs_tape"), ("пленка", "vhs_tape"), ("плёнка", "vhs_tape"), ("vhs", "vhs_tape"), ("tape", "vhs_tape"), ("vhs_tape", "vhs_tape"),
    ("видик", "vhs_player"), ("видак", "vhs_player"), ("видеомагнитофон", "vhs_player"), ("магнитофон", "vhs_player"), ("vhs_player", "vhs_player"),
    ("телик", "crt_tv"), ("телевизор", "crt_tv"), ("рубин", "crt_tv"), ("crt", "crt_tv"), ("crt_tv", "crt_tv"),
    ("радио", "anomaly_radio"), ("радиоприемник", "anomaly_radio"), ("радиоприёмник", "anomaly_radio"), ("radio", "anomaly_radio"), ("anomaly_radio", "anomaly_radio"),
    ("камера", "hi8_camera"), ("hi8", "hi8_camera"), ("hi8_camera", "hi8_camera"),
    ("запретная_кассета", "forbidden_tape"), ("не_смотри", "forbidden_tape"), ("forbidden_tape", "forbidden_tape"),
    // Дикторы
    ("антигравити", "dictor_antigravity"), ("антигравитация", "dictor_antigravity"), ("antigravity", "dictor_antigravity"),
    ("топдиктор", "dictor_antigravity"), ("topdictor", "dictor_antigravity"), ("топ_диктор", "dictor_antigravity"),
    ("созидательный", "dictor_creation"), ("разрушительный", "dictor_destruction"), ("суверенный", "dictor_sovereign"),
    ("богоподобный", "dictor_godlike"), ("вечность", "dictor_eternity"), ("безграничный", "dictor_boundless"),
    ("феникс", "dictor_phoenix"), ("титан_диктор", "dictor_titan"), ("омега", "dictor_omega"), ("альфа", "dictor_alpha"),
    ("хаос", "dictor_chaos"), ("бездна", "dictor_abyss"), ("пустота", "dictor_void"), ("божественный", "dictor_divine"),
];

pub fn find_item(id: &str) -> Option<&'static ShopItem> {
    ITEMS.iter().find(|it| it.id == id)
}

pub fn is_valid_inventory_item(id: &str) -> bool {
    find_item(id).is_some() || id.starts_with("dictor_")
}

pub fn is_dictor_item(item_id: &str) -> bool {
    if item_id.starts_with("dictor_") {
        return true;
    }
    find_item(item_id).is_some_and(|it| it.cat == "tayniy_baniy")
}

pub fn preserve_protected_inventory(
    inv: &serde_json::Map<String, serde_json::Value>,
    preserve_prestige: bool,
) -> serde_json::Map<String, serde_json::Value> {
    let mut out = serde_json::Map::new();
    for (k, v) in inv {
        if is_dictor_item(k) {
            out.insert(k.clone(), v.clone());
        } else if preserve_prestige && find_item(k).is_some_and(|it| it.cat == "prestige") {
            out.insert(k.clone(), v.clone());
        }
    }
    out
}

pub fn resolve_item_id(query: &str) -> Option<&'static str> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return None;
    }
    if let Ok(num) = q.parse::<usize>() {
        let dictors: Vec<&ShopItem> = ITEMS
            .iter()
            .filter(|i| i.id.starts_with("dictor_"))
            .collect();
        if (1..=dictors.len()).contains(&num) {
            return Some(dictors[num - 1].id);
        }
        if let Some(it) = ITEMS.get(num) {
            return Some(it.id);
        }
    }
    if let Some(it) = find_item(&q) {
        return Some(it.id);
    }
    for &(alias, target) in ITEM_ALIASES {
        if alias == q {
            return Some(target);
        }
    }
    let q_norm = q.replace([' ', '_', '-'], "");
    for &(alias, target) in ITEM_ALIASES {
        if alias.replace([' ', '_', '-'], "") == q_norm {
            return Some(target);
        }
    }
    let d_pref = format!("dictor_{q}");
    if let Some(it) = find_item(&d_pref) {
        return Some(it.id);
    }
    for it in ITEMS {
        if it.id.replace('_', "").to_lowercase().contains(&q_norm) {
            return Some(it.id);
        }
    }
    for it in ITEMS {
        let name_clean = it.name.to_lowercase();
        if name_clean.contains(&q) || name_clean.replace([' ', '_'], "").contains(&q_norm) {
            return Some(it.id);
        }
    }
    None
}

pub const CAT_KEYS: &[(&str, &str)] = &[
    ("biz", "🏢 Бизнесы"),
    ("cars", "🚗 Машины"),
    ("prestige", "🌟 Престиж"),
    ("other", "🎒 Разное"),
    ("tayniy_baniy", "🐰 Дикторы"),
    ("analog", "📼 Аналоговый хоррор"),
];

pub fn cat_to_index(cat: &str) -> usize {
    CAT_KEYS
        .iter()
        .position(|(c, _)| *c == cat)
        .unwrap_or(3)
}

pub fn index_to_cat(idx: usize) -> &'static str {
    CAT_KEYS.get(idx).map(|(c, _)| *c).unwrap_or("other")
}

pub fn item_index(item_id: &str) -> Option<usize> {
    ITEMS.iter().position(|it| it.id == item_id)
}

pub fn get_item_by_ref(r: &str) -> Option<&'static str> {
    if let Ok(idx) = r.parse::<usize>() {
        return ITEMS.get(idx).map(|it| it.id);
    }
    find_item(r).map(|it| it.id)
}

pub fn dictors_catalog() -> Vec<(&'static str, String)> {
    ITEMS
        .iter()
        .filter(|it| it.id.starts_with("dictor_"))
        .enumerate()
        .map(|(i, it)| (it.id, format!("{}. {}", i + 1, it.name)))
        .collect()
}

pub fn resolve_dictor_id(query: &str) -> Option<&'static str> {
    let q = query.trim().to_lowercase();
    let dictors: Vec<&ShopItem> = ITEMS.iter().filter(|it| it.id.starts_with("dictor_")).collect();
    if let Ok(num) = q.parse::<usize>() {
        if (1..=dictors.len()).contains(&num) {
            return Some(dictors[num - 1].id);
        }
    }
    for it in &dictors {
        if q == it.id || q == it.id.trim_start_matches("dictor_") {
            return Some(it.id);
        }
    }
    for it in &dictors {
        if it.id.contains(&q) || it.name.to_lowercase().contains(&q) {
            return Some(it.id);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn resolves_aliases_and_dictors() {
        assert_eq!(resolve_item_id("бэха"), Some("бмв"));
        assert_eq!(resolve_item_id("гелик"), Some("гелик"));
        assert_eq!(resolve_item_id("аптечка"), Some("medkit"));
        assert_eq!(resolve_item_id("1"), Some("dictor_common"));
    }

    #[test]
    fn preserves_dictors_and_prestige() {
        let mut inv = serde_json::Map::new();
        inv.insert("семечки".into(), json!(2));
        inv.insert("dictor_common".into(), json!(3));
        inv.insert("prestige_mine".into(), json!(1));

        let only_dictors = preserve_protected_inventory(&inv, false);
        assert_eq!(only_dictors.len(), 1);
        assert_eq!(only_dictors["dictor_common"], 3);

        let with_prestige = preserve_protected_inventory(&inv, true);
        assert_eq!(with_prestige.len(), 2);
        assert_eq!(with_prestige["prestige_mine"], 1);
    }
}
