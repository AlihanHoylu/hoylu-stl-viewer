# Kuyumculuk Otomatik Destek Motoru: Mimari

Durum: Faz 1, mimari önerisi. Onaydan önce kod yazılmaz.

İlgili belgeler: [Araştırma](support-engine-research.md) · [Yol haritası](support-engine-roadmap.md)

## 1. İlkeler

1. **Güvenilirlik önce.** Kısıtlar (adacık desteği, çarpışma, en küçük kalınlık) sert kuraldır, maliyet fonksiyonunda pazarlık konusu olmaz. Simetri, malzeme ve tesviye bu kısıtlar sağlandıktan sonra optimize edilir.
2. **Açıklanabilir ve deterministik.** Aynı girdi ve profil her zaman aynı sonucu verir. Paralel hesaplar sırası belirli biçimde birleştirilir, rastgelelik sabit tohumla yapılır. Her destek noktası neden konduğunu ve hangi seçeneklere tercih edildiğini rapora yazar.
3. **Profil güdümlü.** Üretim parametreleri (uç çapı, gömülme, etki yarıçapı, açılar, raft ölçüleri, yüzey kuralları) kodda değil, sürümlü profil dosyalarında durur. Kod yalnızca fiziksel olarak anlamsız değerleri reddeder (ör. çap ≤ 0). Her profil, değerlerinin kaynağını ve kalibre edilip edilmediğini taşır.
4. **Modüler ve test edilebilir.** Her aşama saf bir fonksiyondur: girdi tiplerinden çıktı tiplerine. Aşamalar ayrı ayrı test edilir ve ayrı ayrı yeniden çalıştırılabilir; örneğin geometri değişmeden yalnızca seçim yeniden yapılabilir.
5. **Mevcut sistemi bozmama.** `mesh-core`, `mesh-repair` ve `nesting`'in genel API'si değişmez. Yeni işler yeni crate'lerde yapılır. Arayüz (`app`) entegrasyonu Faz 4'te, arayüz ekibiyle birlikte yapılır.
6. **Bağımlılık sadeliği.** Faz 2'de yeni dış bağımlılık yok (gerekçesi araştırma belgesi §8'de).

## 2. Koordinatlar ve birimler

- Uzunluklar mm, açılar derece (profilde) ve radyan (kodda). Geometri `f32`, birikimli toplamlar (alan, hacim) `f64`. Bu, `mesh-core` ile aynı.
- Z yukarı. Tabla z = 0 düzlemi; tabla dizimiyle aynı kural.
- Motor modeli şu sırayla işler:
  1. Profildeki ya da kullanıcının verdiği yönlendirme dönüşümü uygulanır.
  2. Model, profildeki **yükseltme** (elevation) kadar tablanın üstüne kaldırılır.
  3. Destekler ve raft z = 0 ile model arasında kurulur.
- Çıktı, tabla dizimine verildiğinde yalnızca Z ekseninde döner ve ötelenir. Bu, desteklerin geçerliliğini bozmaz.

## 3. Crate yapısı

```text
crates/
  mesh-core/      (değişmez) Mesh, Aabb, STL, analyze()
  mesh-repair/    (değişmez) onarım
  nesting/        (değişmez) tabla dizimi; destekli mesh'i doğrudan kabul eder
  mesh-query/     YENİ  BVH, ışın, en yakın nokta, segment/kapsül mesafesi, içeride mi testi
  slicing/        YENİ  katman ızgarası, katman maskesi rasterleştirme, bağlı bileşen,
                        uzaklık dönüşümü, iskelet; destekli modelin son doğrulaması da bunu kullanır
  support/        YENİ  destek motoru: profil, analiz, aday, puan, seçim, ağaç, geometri, doğrulama, rapor
  cli/            `hoylu support …` alt komutları (Faz 2)
  app/            Faz 4: önizleme ve elle düzenleme (arayüz ekibiyle)
```

Neden üç yeni crate?

- **`mesh-query`:** Işın ve mesafe sorguları yalnızca destek için değil, ileride arayüzde fareyle yüzey seçmek (yasak bölge boyama, destek taşıma) ve onarım için de gerekli. `mesh-core`'a eklemek yerine ayrı tutmak, mevcut ve iyi test edilmiş çekirdeğe dokunmamak demek.
- **`slicing`:** Katman analizi hem destek motorunun girdisi hem de son doğrulamanın aracı. İleride baskı süresi tahmini ve katman önizlemesi için de kullanılabilir. Destek mantığından bağımsız, saf geometri.
- **`support`:** Kuyumculuk kararları yalnızca burada. Diğer crate'ler hiçbir kuyumculuk kuralı bilmez.

Bağımlılık yönü tek yönlü: `support → slicing, mesh-query, mesh-core`, `slicing → mesh-core`, `mesh-query → mesh-core`. `nesting` destek motorunu tanımaz; destekli mesh'i sıradan bir parça gibi dizer.

## 4. İşlem hattı

Kullanıcının önerdiği hat, mevcut mimariye şöyle eşlenir:

| # | Aşama | Modül | Faz 2 (MVP) | Sonra |
|---|---|---|---|---|
| 1 | Mesh doğrulama | `support::validate_input` → `mesh_core::analyze` | `is_print_ready()` değilse durur ve onarım önerir. | – |
| 2 | Geometrik özellik analizi | `support::features` | Yüzük ekseni ve yüzey sınıfları (iç, dış, yan, üst); basit SDF kalınlığı; yerel minimumlar. | Eğrilik, koni ışınlı SDF, görsel belirginlik |
| 3 | Simetri tespiti | `support::symmetry` | – | Faz 3 |
| 4 | Yönlendirme analizi | `support::orientation` | Kullanıcının verdiği dönüşüm. | Faz 4: aday yönler arasında puanlı arama |
| 5 | Katman tabanlı adacık tespiti | `slicing` + `support::layers` | Piksel maskesi, bağlı bileşen, adacık, katmanlar arası bölge birleşimi. | – |
| 6 | Overhang analizi | `support::layers` + `support::features` | Yarımada pikselleri (uzaklık dönüşümü) ve yüz açısı. | – |
| 7 | Destek adayı üretimi | `support::candidates` | Adacık ve yarımada örnekleri, yüzey Poisson örnekleri, yerel minimumlar; yüzeye oturtma. | Simetrik eşler |
| 8 | Aday puanlama | `support::score` | Yüzey hasarı (yüzey sınıfı ve kalınlık), hacim, ayak izi. | Söküm erişimi, simetri sapması, tesviye süresi |
| 9 | Destek optimizasyonu | `support::optimize` | Ağırlıklı açgözlü küme örtüsü, ters eleme, takas. | Simetrik çift seçimi, kalıcı noktalarla yeniden optimizasyon |
| 10 | Destek geometrisi | `support::tree` + `support::mesher` | Uç, gömülme, kopma boynu, baş, gövde, taban, raft. Önce dikey, sonra iki seviyeli birleşme. | Tam koni birleştirmeli ağaç, çapraz bağ, kalın ana gövde |
| 11 | Çarpışma ve erişim doğrulama | `support::validate` + `mesh-query` | Kapsül–mesh mesafesi; çarpan desteği eğme veya bırakma. | Pense erişim konisi |
| 12 | Son katman doğrulaması | `slicing` (model ∪ destek) | Desteksiz adacık sayısı 0 olmalı; katman alanı profili. | Göreli mekanik risk |
| 13 | Tabla dizimi | `nesting` (değişmez) | Destekli birleşik mesh parça olarak verilir. | Faz 4: arayüz |
| 14 | STL dışa aktarma | `mesh_core::stl` | `model.stl`, `supports.stl`, `supported.stl`, `report.json` | 3MF |

Simetri (3) Faz 2'de yok; ama aday ve seçim aşamaları simetri bilgisini sonradan alabilecek biçimde tasarlanır (§6.7).

## 5. Veri yapıları

Aşağıdaki tipler taslaktır; adlar ve alanlar implementasyonda inceltilir.

### 5.1 Girdi ve profil

```rust
/// Everything the engine needs; no global state.
pub struct SupportInput<'a> {
    pub mesh: &'a Mesh,
    /// Applied before anything else: the print orientation.
    pub orientation: Mat4,
    /// Triangles the operator marked: never touch / must support.
    pub forbidden: TriangleSet,
    pub required: TriangleSet,
    /// Supports placed or kept by the operator; the optimiser keeps them.
    pub permanent: Vec<PermanentSupport>,
}

/// Loaded from a versioned JSON file. All lengths in mm.
pub struct Profile {
    pub schema: u32,
    pub name: String,
    pub provenance: Provenance,      // where the numbers come from
    pub printer: PrinterProfile,     // pixel pitch, layer height, plate size
    pub resin: ResinProfile,         // load factors, self-supporting distance
    pub supports: SupportGeometry,   // tip, neck, head, shaft, base, raft
    pub placement: PlacementRules,   // influence curve, island thresholds, weights
    pub surfaces: SurfaceRules,      // per surface class: allowed / penalty / tip size
}

pub struct Provenance {
    pub source: String,              // e.g. "starting values from literature"
    pub calibrated: bool,            // false until test prints confirm it
    pub notes: String,
}
```

Örnek profil, yalnızca biçimi göstermek için. Değerler literatürden **başlangıç** değerleridir, kalibre edilmemiştir:

```json
{
  "schema": 1,
  "name": "yuzuk-baslangic",
  "provenance": { "source": "PrusaSlicer varsayılanları ve Formlabs 2017 raporundan başlangıç değerleri", "calibrated": false, "notes": "Test baskısı yapılmadan üretimde kullanılmamalı" },
  "printer": { "pixel_um": [25, 25], "layer_um": 25, "plate_mm": [200, 125, 200] },
  "resin": { "self_support_mm": 1.5, "contact_area_ratio": null },
  "supports": {
    "tip_diameter": 0.4, "penetration": 0.2,
    "neck": { "diameter": 0.3, "length": 0.5 },
    "head": { "length": 1.0, "back_diameter": 0.8 },
    "shaft_diameter": 1.0, "max_tilt_deg": 30,
    "base": { "diameter": 3.0, "height": 1.0 },
    "raft": { "thickness": 1.0, "margin": 1.5, "chamfer_deg": 45 },
    "elevation": 5.0, "segments": 12
  },
  "placement": {
    "influence_curve": [[0.0, 3.2], [4.0, 4.0], [15.0, 5.0]],
    "island_min_pixels": 10, "island_overlap_ratio": 0.25,
    "weights": { "volume": 1, "count": 2, "surface": 4, "removal": 2, "symmetry": 1, "footprint": 1 }
  },
  "surfaces": {
    "ring_inner": { "allowed": true, "penalty": 3.0 },
    "ring_outer_bottom": { "allowed": true, "penalty": 0.5 },
    "ring_side": { "allowed": true, "penalty": 1.0 },
    "ring_top": { "allowed": false },
    "thin": { "allowed": false, "below_mm": 0.5 }
  }
}
```

`contact_area_ratio: null` bilinçli bir boşluk. Mekanik yük kontrolü kalibrasyon değeri girilene kadar yalnızca uyarı üretir, karar vermez (§6.8).

### 5.2 Analiz sonuçları

```rust
pub struct ModelAnalysis {
    pub layers: LayerSummary,          // per layer: area, components (bbox, area, centroid)
    pub regions: RegionForest,         // components linked bottom-up (union-find over layers)
    pub islands: Vec<Island>,
    pub overhangs: Vec<OverhangRegion>,
    pub local_minima: Vec<u32>,        // vertex indices
    pub surface_class: Vec<SurfaceClass>, // per triangle
    pub thickness: Vec<f32>,           // per triangle, mm (SDF)
    pub ring: Option<RingFrame>,       // axis, centre, inner/outer radius
    pub symmetry: Option<SymmetryPlane>, // Faz 3
}

pub struct Island {
    pub id: u32,
    pub layer: u32,
    pub z: f32,
    pub area_mm2: f32,
    pub centroid: Vec2,
    pub kind: IslandKind,              // Small / Thin / Thick, by size and width
    pub pixels: PixelRegion,           // run-length rows, for sampling and debugging
}

pub enum SurfaceClass { RingInner, RingOuterBottom, RingSide, RingTop, Generic, Thin }
```

### 5.3 Adaylar, seçim ve açıklama

```rust
pub struct Candidate {
    pub id: u32,
    pub contact: Vec3,                 // on the model surface
    pub normal: Vec3,
    pub triangle: u32,
    pub origin: CandidateOrigin,       // Island(id) / Peninsula(id) / Slope / LocalMinimum(v) / Permanent / Required
    pub covers: Vec<DemandId>,         // demand samples within its influence
    pub cost: CostBreakdown,
    pub feasible: Result<(), Infeasible>, // why it cannot be used, if not
}

pub struct CostBreakdown {             // each term normalised to 0..1 before weighting
    pub surface: f32, pub removal: f32, pub volume: f32,
    pub footprint: f32, pub symmetry: f32, pub total: f32,
}

pub struct Decision {                  // one per chosen support, written to report.json
    pub candidate: u32,
    pub reasons: Vec<DemandId>,        // what it is needed for
    pub alternatives: Vec<(u32, f32)>, // best rejected candidates and their cost
}
```

### 5.4 Destek ağacı ve çıktı

Destekler önce parametrik bir grafik olarak kurulur, mesh'e en sonda çevrilir. Böylece elle düzenleme ve yeniden üretim geometri düzeyinde değil grafik düzeyinde yapılır.

```rust
pub struct SupportTree {
    pub nodes: Vec<Node>,              // Contact, Junction, Base
    pub segments: Vec<Segment>,        // Tip, Neck, Head, Shaft, Branch, Brace
    pub raft: Option<Raft>,
}

pub struct Segment {
    pub kind: SegmentKind,
    pub from: NodeId, pub to: NodeId,
    pub r_from: f32, pub r_to: f32,    // a cone; equal radii make a cylinder
}

pub struct SupportResult {
    pub model: Mesh,                   // oriented and elevated
    pub supports: Mesh,                // separate closed shells
    pub tree: SupportTree,
    pub analysis: ModelAnalysis,
    pub report: SupportReport,         // decisions, warnings, metrics, timings
}

impl SupportResult {
    /// Model and supports in one mesh, ready for nesting and export.
    pub fn combined(&self) -> Mesh { … }
}
```

## 6. Algoritmalar (aşama aşama)

### 6.1 Mesh doğrulama

- `mesh_core::analyze` çalıştırılır. Açık kenar, üç yüzün paylaştığı kenar, ters yüz ya da ters kabuk varsa motor durur ve `mesh-repair` önerir. Katman rasterleştirmesi kapalı ve tutarlı yönlü kabuk ister (§6.3).
- Kabuk sayısı rapora yazılır. Hazır destekli bir dosya (birden fazla kabuk, alt kabuklar ince ve uzun) gelirse uyarı verilir.

### 6.2 Geometrik özellikler

- **Yerel minimum:** komşularının hepsi daha yüksek olan köşe. Gürültülü mesh'te bir mesafe yarıçapı (profil) içindeki en düşük köşe alınır.
- **Yüz açısı:** normalin −Z ile yaptığı açı. Profildeki kritik açıdan düşük olan aşağı bakan yüzler "eğim desteği" adayı olur.
- **Kalınlık (basit SDF):** her üçgen için normalin tersi yönünde ışın atılır; karşı yüzeye mesafe kalınlıktır. Faz 3'te koni ışın (Shapira ve ark.) eklenir. Profildeki eşiğin altı `SurfaceClass::Thin` olur; varsayılan kural yasak.
- **Yüzük çerçevesi (Faz 2'nin kuyumculuğa özgü parçası):**
  - Alan ağırlıklı yüzey noktalarının PCA'sı yapılır. En küçük varyanslı eksen ve ortadaki boşluk, yüzük ekseni adayını verir.
  - Doğrulamak için eksen boyunca merkezden atılan ışınlar her yönde yüzeye çarpmalı (halka testi).
  - Bulunursa her üçgen eksene göre sınıflanır: iç yüz (normal eksene dönük), dış yüz, yan yüz (normal eksene paralel) ve "üst" bölge (yüzük başı: dış yarıçapın bandı aştığı açısal sektör).
  - Bulunamazsa `Generic` kullanılır ve yalnızca genel kurallar uygulanır.
  - **[Varsayım]** Tek taşlı ve büyük başlı yüzüklerde eksen tespiti veri setiyle sınanmalı.

### 6.3 Katman analizi (`slicing`)

**Neden piksel?** MSLA yazıcı katmanı piksel olarak pozlar. Adacık ve "yeterli temas" kararı pikselde verilirse yazıcının gördüğüyle aynı şey analiz edilir. UVtools da böyle çalışır. Çokgen kesme kütüphanesi gerekmez, dejenere çokgen durumları olmaz, her katman bağımsız olduğu için paralel hesaplanır.

- **Izgara:** XY'de yazıcı piksel aralığı, gerekirse profilde bir alt örnekleme katsayısıyla daha ince. Z'de katman kalınlığı; örnek katmanın ortasında alınır.
- **Rasterleştirme:**
  - Üçgenler en düşük z'ye göre bir kez sıralanır.
  - Her katman için o z'yi kesen üçgenlerden yönlü kesit segmentleri çıkar. Segmentin yönü üçgen normalinden gelir.
  - Tarama satırlarıyla **sıfırdan farklı sarım** (nonzero winding) kuralına göre doldurulur. Tutarlı yönlü kabuklarda bu, birbirine giren kabukların **birleşimini** verir; dilimleyicinin yaptığı da budur.
- **Bağlı bileşen:** 4-komşuluk varsayılan (UVtools gibi), profilden 8 seçilebilir. Satır bazlı işaretleme ve birleşim–bul (union-find) kullanılır.
- **Katmanlar arası bağ:** k katmanındaki bir bileşen, k−1 katmanındaki bileşenlerle en az `island_min_pixels` ya da alanının `island_overlap_ratio` katı kadar örtüşüyorsa bağlıdır. Bu eşikler UVtools'un modelinden esinlenmiştir, değerleri profilden gelir.
- **Adacık:** bağı olmayan bileşen. Yükseltilmiş modelde modelin en alt katmanları da adacıktır; doğrusu da budur, model tamamen desteklerle taşınır.
- **Bölge ormanı:** bileşenler alttan yukarı birleşim–bul ile 3B bölgelere bağlanır. Bir destek, bir talebi ancak talebin katmanına kadar aynı 3B bölgedeyse taşıyabilir. Bu, PrusaSlicer'daki "bağlı parçalardan gelen yakın noktalar" fikrinin bağımsız ve kesin bir formülasyonu.
- **Yarımada (geniş overhang):**
  - Önceki katman maskesinin tümleyeni üzerinde Öklid uzaklık dönüşümü yapılır (Felzenszwalb–Huttenlocher).
  - Mevcut katmanda önceki katmana uzaklığı `self_support_mm`'den büyük pikseller yarımadadır.
  - Genişliği eşikten büyük yarımada bölgeleri adacık gibi örneklenir. İnceler kenar örnekleriyle karşılanır.
- **Bellek:**
  - Analiz akış halinde yapılır; yalnızca önceki ve mevcut katman maskesi tutulur.
  - Kalıcı olan özet verilerdir: bileşen kutuları, alanlar, ağırlık merkezleri ve adacık piksel bölgeleri (satır uzunluğu kodlu).
  - Ölçek: 25 mm'lik bir yüzük, 25 µm pikselde katman başına yaklaşık 1000 × 1000 piksel ve 1000 katman demek. Bit maskesi katman başına ~125 KB.

### 6.4 Talep örnekleri

Desteklenmesi gereken her şey bir **talep** (demand) noktasına çevrilir. Her talep katmanını, XY konumunu, bölgesini ve kaynağını bilir.

| Kaynak | Örnekleme |
|---|---|
| Küçük adacık (alan < eşik) | Adacık içindeki en yakın piksel; kütle merkezi dışarı düşebileceği için iç noktaya taşınır. |
| İnce adacık (uzaklık dönüşümüne göre en büyük genişlik < eşik) | Uzaklık dönüşümünün sırtı (iskelet) boyunca, etki yarıçapına göre aralıklı. |
| Kalın adacık | Kenardan içeride bir halka boyunca ve iç bölgede Poisson disk. |
| Yarımada | Kalın adacık gibi. |
| Eğim yüzleri | Yüzeyde Poisson disk (aralık profilden). |
| Yerel minimum | Köşenin kendisi. |
| Zorunlu bölge (operatör) | Bölge içinde Poisson disk. |

Bu boyut sınıflaması PrusaSlicer'ın ada sınıflamasına benzer. Eşikler uç çapından değil, profilden doğrudan gelir.

### 6.5 Aday üretimi ve yüzeye oturtma

- Her talep için, talebin XY'sinde aşağıdan yukarı ışın atılır ve talebin katmanına en yakın **aşağı bakan** model yüzeyi bulunur. Aday temas noktası bu yüzeydir.
- Ek adaylar: aşağı bakan yüzeylerde Poisson disk örnekleri, yerel minimumlar ve kalıcı noktalar.
- Her adaya yüzey sınıfı, kalınlık ve normal açısı eklenir. Yasak sınıfa düşen aday `feasible = Err(Forbidden)` olur ama raporda kalır. Böylece "bu adacık neden desteklenemedi" sorusu cevaplanabilir.
- **Örtü ilişkisi:** aday c, talep d'yi şu koşullarda taşır:
  - aynı bölgedeyse (d'nin katmanında),
  - `z_c ≤ z_d` ise,
  - yatay mesafe `r(z_d − z_c)`'den küçükse.

  `r`, profildeki etki eğrisidir (yüksekliğe göre parçalı doğrusal).

### 6.6 Puanlama

Her terim önce 0..1 aralığına normalize edilir, sonra profildeki ağırlıklarla toplanır:

| Terim | Hesap | Normalizasyon |
|---|---|---|
| Yüzey hasarı | Yüzey sınıfı cezası × uç alanı; kalınlık eşiğe yaklaştıkça artar. | Profildeki en büyük cezaya bölünür. |
| Hacim | Temas noktasından tabana tahmini destek uzunluğu × kesit alanı. | Modelin yüksekliği × gövde kesitiyle bölünür. |
| Ayak izi | Destek tabanının modelin XY izdüşümü dışına taşması. | Taban alanına bölünür. |
| Söküm (Faz 3) | Temas çevresindeki boş koni açısı; komşu temaslara uzaklık. | 0 (tam erişim) .. 1 (erişim yok) |
| Simetri sapması (Faz 3) | Yansıtılmış adaya en yakın seçili adayın uzaklığı. | Etki yarıçapına bölünür. |

Destek sayısı bir aday terimi değil, seçimin kendisidir: her seçim sabit bir "sayı" maliyeti ekler. Bu ağırlık yükseldikçe daha az ama daha iyi konumlanmış destek seçilir.

### 6.7 Seçim (optimizasyon)

Problem: tüm talepleri örten, toplam maliyeti en düşük aday kümesini bulmak. Bu, ağırlıklı küme örtüsüdür (NP-zor).

1. **Zorunlular:** kalıcı noktalar ve operatörün zorunlu bölgeleri önce seçilir.
2. **Açgözlü seçim:** her adımda "maliyet / yeni örttüğü talep sayısı" oranı en düşük uygun aday seçilir. Eşitlikte aday kimliğiyle karar verilir (deterministik).
3. **Ters eleme:** seçilenler pahalıdan ucuza denenir. Çıkarıldığında örtü bozulmuyorsa çıkarılır.
4. **Takas:** her seçili aday için, aynı talepleri daha ucuza örten tek bir aday varsa yer değiştirilir. Belirli bir tur sayısı ya da iyileşme kalmayana kadar sürer.
5. **Örtülemeyen talepler:** hiçbir uygun aday yoksa (ör. talep yasak bölgede) rapora "desteklenemedi" uyarısı yazılır. Motor sessizce destek atlamaz.
6. **Simetri (Faz 3):** simetri düzlemi varsa aday çiftleri birlikte değerlendirilir. Çiftin örttüğü talepler birleşimdir, maliyeti iki maliyetin toplamı ile simetri ödülüdür. Güvenilirlik kısıtı her zaman tek adaylarla da sağlanabilir; simetri yalnızca maliyeti etkiler.

Kalite kontrolü: testlerde küçük vakalar `good_lp` + `microlp` ile tam çözülür ve açgözlü çözümle kıyaslanır. Hedef, maliyet farkının %10'un altında olması **[Varsayım]**. Ürün bu çözücüye bağımlı olmaz.

### 6.8 Mekanik kontrol

Faz 2'de kalibrasyon yok. Bu yüzden mekanik kontrol iki katmanlıdır:

- **Sert kural (geometrik):**
  - Her adacıkta en az 1 destek.
  - Alanı profildeki eşiği aşan adacıkta en az 2.
  - Gövde çapı ve en uzun eğimsiz uzunluk sınırları profilden gelir.
- **Yük uyarısı:**
  - Her 3B bölge için, kendi desteklerinin taşıdığı en büyük katman kesit alanı `A_max` hesaplanır. Ayrılma kuvveti kesit alanıyla artar (araştırma §3).
  - Temas alanları toplamı `ΣA_tip`'tir. `ΣA_tip / A_max` oranı profildeki `contact_area_ratio`'nun altındaysa yoğunluk artırılır.
  - Değer `null` ise yalnızca rapora oran yazılır ve "kalibre edilmedi" uyarısı verilir.
  - Bu, Clever Support'un açıkça sınırlama olarak belirttiği "yapısal değerlendirme yok" eksiğini kalibrasyonla kapatmanın en basit yolu.

### 6.9 Ağaç ve geometri

- **Destek parçaları** (hepsi profilden):
  - **Temas ucu:** küre ya da sivri uç, çapı yüzey sınıfına göre değişebilir.
  - **Gömülme:** uç modele bu kadar girer.
  - **Kopma boynu:** en ince kesit, uçtan biraz uzakta; kontrollü kopma noktası.
  - **Baş:** boyundan gövde çapına koni.
  - **Gövde ve dal:** silindir ya da hafif konik.
  - **Taban konisi.**
  - **Raft:** tabanların zarfı ile kenar payı, pahlı kenar.
- **Faz 2 yönlendirme:**
  1. Temas noktasından aşağı doğru dikey gövde denenir.
  2. Altta model varsa (yüzüğün alt gövdesi gibi), `max_tilt_deg` içinde eğik yollar denenir.
  3. Olmazsa yakındaki bir gövdeye bir dalla bağlanılır; bu, iki seviyeli birleşme.
  4. Olmazsa ve profil izin veriyorsa modele bağlanılır; varsayılanda kapalıdır, çünkü kuyumculukta iz demektir.
  5. Hiçbiri olmazsa "yönlendirilemedi" uyarısı verilir ve aday seçimi o talep için yeniden yapılır.
- **Faz 3 ağaç:** Clever Support'un açgözlü koni birleştirmesinin bağımsız bir uygulaması. Akış:
  - Talepler yukarıdan aşağı işlenir; her düğümün destek konisi profildeki en büyük eğim açısıyla tanımlanır.
  - En yakın koni–koni ya da koni–zemin kesişimine bağlanılır.
  - Birleşen dalın çapı taşıdığı toplam uzunluk ve yükle büyür.
  - Kuyumculuk kısıtları: dalların en uzun uzunluğu, bir birleşme noktasındaki en fazla dal sayısı ve söküm için "grup halinde koparma" (bir gövdeye bağlı uçlar birlikte kopar).
- **Mesh üretimi:**
  - Her segment kapalı bir kabuk (kapaklı silindir ya da koni), her birleşme bir küre olur. Kabuklar birbirine ve modele girer; mevcut analiz bunu hata saymaz, dilimleyiciler birleşim olarak basar.
  - Segment başına yan sayısı profilden gelir. Üçgen sayısı rapora yazılır.

### 6.10 Çarpışma ve erişim

- Her segment, yarıçapı + `safety_distance` olan bir kapsül olarak modelle sınanır (`mesh-query`: segment–üçgen en yakın mesafe, BVH ile).
- Temas ucu ve gömülme kısmı bu sınamanın dışındadır; modelle zaten temas etmeleri gerekir.
- Faz 3 erişim: temas noktasının çevresinde, gövde ekseni etrafında profildeki pense açısıyla bir koni içinde belirli bir mesafe boyunca model olmamalı (ışın örneklemesi).

### 6.11 Son doğrulama

- Model, destekler ve raft birlikte yeniden dilimlenir. Tabandan (raft) bağlı olmayan bileşen kalmamalı; kalırsa rapora katman ve konumuyla yazılır ve sonuç "geçersiz" sayılır.
- Katman alanı profili ve katmanlar arası alan sıçramaları UVtools'taki gibi **göreli** risk olarak rapora yazılır. Baskı hatası tahmini olarak sunulmaz.

## 7. Profiller

- **Dosya:** `profiles/*.json`. Şema numarasıyla sürümlenir; eski şemalar dönüştürülür.
- **Katmanlar:** yazıcı + reçine + destek stili. Örneğin "yüzük dökülebilir reçine" ile "küpe standart reçine" ayrı profillerdir.
- **İçerik ve davranış:**
  - Her profil `provenance.calibrated` alanını taşır. `false` ise CLI ve ileride arayüz bunu açıkça gösterir.
  - Kod yalnızca **anlamsal sınır** denetler (pozitiflik, uç ≤ gövde, boyun ≤ baş gibi). Sayısal varsayılan değer koda yazılmaz. Depoda yalnızca "başlangıç" profili, kaynaklarıyla birlikte durur.
  - Rapor, kullanılan profilin tam kopyasını ve özetini içerir. Bir baskı sonucu hangi parametrelerle elde edildiği her zaman bilinir.

## 8. Açıklanabilirlik ve kullanıcı kontrolü

`report.json` şunları içerir:

- girdi özeti,
- profil,
- her aşamanın süresi,
- adacıklar ve yarımadalar,
- her seçili destek için `Decision`: neden gerektiği, örttüğü talepler, maliyet dökümü ve en iyi alternatifleri,
- desteklenemeyen talepler ve nedenleri,
- son doğrulama sonucu,
- metrikler (destek sayısı, hacim, temas alanı, ayak izi).

Uzun vadeli kullanıcı kontrolü (Faz 4) bu yapıların üstüne kurulur:

- **Yasak ve zorunlu bölge:** `SupportInput::forbidden` ve `required` (arayüzde üçgen boyama).
- **Elle ekleme, silme ve taşıma:** `permanent` listesi. Optimizasyon bunları korur ve çevrelerini yeniden dengeler.
- **Kalınlık değiştirme:** segment yarıçapı düzeyinde; grafik yeniden mesh'lenir.
- **Yoğunluk:** etki eğrisinin ölçeği.
- **Yeniden optimizasyon:** analiz ve adaylar önbellekte kalır. Yalnızca seçim ve geometri tekrar çalışır.

## 9. Tabla dizimiyle entegrasyon

- `nesting` her parçanın **tüm üçgenlerinin** üstten izdüşümünü ayak izi olarak kullanır ve parçayı `bounds.min.z` tabana gelecek biçimde koyar.
- `SupportResult::combined()` (model, destekler ve raft) parça olarak verildiğinde:
  - raftın altı z = 0'a gelir,
  - destek ve raft alanı ayak izine kendiliğinden girer,
  - Z dönmesi desteği bozmaz.

  **Yani `nesting` crate'inde değişiklik gerekmez.** Kullanıcının "dizim motoru destek alanını hesaba katmalı" gereksinimi mevcut tasarımla karşılanıyor.
- **Veri paylaşımı:** motor ayrıca raft dış hattını (`SupportResult::footprint()`) verebilir. Dizim ileride bunu hızlandırma için kullanabilir; şart değil.
- **Dikkat:** açılı basılan bir yüzüğün raftı dik basılandan büyük olur, tablaya daha az parça sığar. Bu bilgi rapora yazılır (ayak izi alanı).
- **NovaFab:** destekli birleşik STL'yi kendi desteğini eklemeden ve konumu koruyarak dilimlemesi gerekir. Bu doğrulanmadı (araştırma §9).

## 10. Performans beklentileri

Hedefler, 8 çekirdekli bir masaüstü için tahmindir ve Faz 2'de ölçülecektir **[Varsayım]**. Örnek model: 25 mm yüzük, 300 bin üçgen, 25 µm piksel ve katman.

| Aşama | Hedef | Gerekçe |
|---|---|---|
| BVH kurulumu | < 0,3 s | Ortanca bölmeli BVH, 300 bin üçgen |
| Katman rasterleştirme ve bileşenler | < 2 s | ~1000 katman × ~1 M piksel; katmanlar paralel; satır bazlı işlemler |
| Özellikler (SDF, yüzük çerçevesi) | < 1 s | Üçgen başına 1 ışın (Faz 2) |
| Aday, örtü ve seçim | < 1 s | Birkaç bin talep ve aday; ızgara tabanlı komşuluk |
| Geometri ve çarpışma | < 1 s | Yüzlerce segment × BVH sorgusu |
| Son doğrulama | < 2 s | Rasterleştirmeyle aynı |
| **Toplam** | **< 8 s** | Tek model; tabla için modeller paralel işlenebilir |

Bellek hedefi < 500 MB. Katman maskeleri akış halinde işlendiği için model yüksekliğinden bağımsız.

## 11. Test stratejisi

1. **Birim testleri (her crate):**
   - `mesh-query`: ışın ve en yakın noktada kaba kuvvet sonucuyla eşitlik.
   - `slicing`: küp, silindir ve küre için alan analitik değere 1 piksel içinde; birbirine giren iki kabukta birleşim; delikli bölüm.
   - Uzaklık dönüşümü ve bileşen etiketleme bilinen küçük görüntülerde.
2. **Üretilmiş geometriler** (`mesh_core::primitives` genişletilir):
   - havada asılı küp (tek adacık),
   - T biçimli çıkıntı (yarımada),
   - torus/halka (yüzük çerçevesi),
   - ince tel (ince adacık),
   - üstte iki adacığın birleştiği köprü (bölge ormanı).
3. **Özellik (property) testleri:**
   - Rastgele ama sabit tohumlu modellerde: seçim sonrası her talep örtülü ya da raporda "desteklenemedi" olarak duruyor.
   - Son doğrulamada adacık yok.
   - Destekler modelle güvenlik mesafesinden yakın değil.
   - Aynı girdi iki kez aynı sonucu veriyor (determinizm).
4. **Altın testler:** `testdata` modellerinde destek sayısı ve hacmi beklenen aralıkta. Değişiklik bilinçli ise beklenen değerler güncellenir.
5. **Kıyas testleri:** küçük vakalarda açgözlü seçim ile ILP optimumu.
6. **Veri seti karşılaştırması:**
   - `dataset/<ad>/{raw.stl, supported.stl, supports.stl, metadata.json}` üzerinde otomatik ve elle desteklemenin metrikleri yan yana raporlanır (yol haritası §5).
   - Operatör dosyasında destekler model ile tek dosyadaysa, `raw.stl`'deki kabuklarla eşleşmeyen kabuklar destek sayılır.
7. **Performans:** `cargo bench` yerine CLI'da `--timings`; CI'da süre eşiği (gerileme kontrolü).
8. **Fiziksel doğrulama:** kalibrasyon kuponları ve gerçek yüzükler (yol haritası §4).

## 12. Teknik riskler

| Risk | Etki | Azaltma |
|---|---|---|
| Mekanik model kalibre değil | Kopan ya da gereksiz çok destek | Sert kurallar ve uyarı; kalibrasyon kuponları; profil `calibrated` alanı |
| Kuyumculuk pratiği operatöre göre değişiyor | Yanlış yüzeye destek | Yüzey kuralları profilde; Faz 2 başında operatör görüşmesi; veri seti |
| Piksel çözünürlüğü yetmiyor (çok ince tel) | Kaçan adacık | Alt örnekleme katsayısı; mesh yerel minimumlarıyla çapraz kontrol |
| Girdi mesh bozuk | Yanlış raster | Doğrulama aşaması onarım ister; analiz sonucu rapora |
| Yüzük ekseni yanlış bulunur | Yanlış yüzey sınıfı | Halka testi; bulunamazsa `Generic`; operatör düzeltmesi |
| Çarpışma testi sızdırır | Desteğin modele gömülmesi | Kaba kuvvet ile kıyaslanan BVH testleri; son katman doğrulaması |
| Açgözlü seçim zayıf kalır | Fazla destek | Ters eleme ve takas; ILP kıyası; gerekirse yerel arama |
| AGPL kod bulaşması | Lisans sorunu | Bağımsız implementasyon kuralı; kod incelemesinde kaynak kontrolü |
| Arayüz ekibiyle çakışma | Birleştirme sorunları | Motor `app`'e dokunmaz; Faz 4'e kadar yalnızca CLI |
| NovaFab destekli STL'yi beklenmedik işler | Uyumsuzluk | Faz 2 sonunda tek parçalı uçtan uca deneme |
| Döküm yolluğu ile destek çakışması | Döküm sorunu | Profilde "yolluk bölgesi" (zorunlu ya da yasak); operatörle netleştirme |
