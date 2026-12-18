# Kuyumculuk Otomatik Destek Motoru: Araştırma

Durum: Faz 1, araştırma. Tarih: 2026-12-18. Bu belge bir karar önerisidir; implementasyon onaydan sonra başlar.

İlgili belgeler: [Mimari](support-engine-architecture.md) · [Yol haritası](support-engine-roadmap.md)

## 0. Bu belgede kullanılan işaretler

| İşaret | Anlamı |
|---|---|
| **[Kaynak]** | Bu çalışmada birincil kaynaktan (kaynak kodu, makale metni, resmî belge) okunarak doğrulandı. |
| **[Özet]** | Yalnızca özet, arama sonucu ya da ikincil kaynak üzerinden görüldü; ayrıntılar doğrulanmadı. |
| **[Literatür]** | Yaygın bilinen bir yöntem; bu çalışmada kaynağı yeniden okunmadı. Kullanmadan önce doğrulanmalı. |
| **[Varsayım]** | Doğrulanmamış varsayım. Operatörler, gerçek baskılar veya veri setiyle doğrulanmalı. |

## 1. Özet

- Hedef, genel amaçlı bir dilimleyicinin otomatik desteğini kopyalamak değil. Hedef, kuyumculuk operatörünün kararlarını (adacık, söküm, yüzey, simetri, döküm) açıklanabilir ve deterministik kurallarla modellemek.
- Açık kaynakta bu işe en yakın, olgun uygulama PrusaSlicer'ın SLA modülü (2.9.8, Aralık 2026). Lisansı **AGPL-3.0**. Kodu kopyalanmamalı ve satır satır taşınmamalı. Algoritma fikirleri yayınlanmış makalelerden ve bu belgedeki bağımsız tariflerden yeniden yazılmalı (bkz. §7).
- Önerilen yaklaşımın ana hatları:
  - **Katman analizi:** yazıcı pikseliyle aynı çözünürlükte katman rasterleştirme ve bağlı bileşen analizi. Reçine yazıcı katmanı piksel olarak pozladığı için bu model gerçeğe en yakın olanı. Çokgen kesme kütüphanesi gerektirmez ve paralel çalışır.
  - **Destek noktaları:** bir aday kümesinden ağırlıklı açgözlü küme örtüsü (greedy set cover) ile seçilir, ardından yerel iyileştirme yapılır.
  - **Ağaç desteği:** Clever Support tarzı koni birleştirmeyle kurulur. Kuyumculuğa özgü kısıtlar (dallar arası en büyük uzunluk, model üstüne bağlanmama, kopma boynu) profilden gelir.
- En büyük teknik risk mekanik modeldir: ayrılma (peel) kuvveti, reçinenin yeşil (tam kürlenmemiş) dayanımı, uç kapasitesi. Literatür bunu genelde "katman kesit alanıyla orantılı" diye ele alır, ama sayısal değerler yazıcıya ve reçineye bağlıdır. Kalibrasyonsuz hiçbir sayı "doğrulanmış" diye koda gömülmemeli.
- Kuyumculuk pratiği kaynaklar arasında çelişiyor (destek yüzüğün iç yüzüne mi dışına mı, yüzük dik mi açılı mı). Bu kararlar koda değil profile yazılmalı ve operatörlerle netleştirilmeli (bkz. §5.3).

## 2. Mevcut uygulamanın mimarisi (destek motoru açısından)

Hoylu bir Rust workspace'i: `crates/*`, edition 2024, lisans GPL-3.0-or-later. Sürüm 0.3.1. Uygulama adı arayüz ekibi tarafından "HoyluPP" olarak değiştiriliyor.

| Crate | Görevi | Destek motoru için önemi |
|---|---|---|
| `mesh-core` | STL okuma/yazma (`stl`), indeksli mesh (`Mesh { positions: Vec<Vec3>, triangles: Vec<[u32; 3]> }`), `Aabb`, kenar topolojisi (`topology`), analiz (`analyze` → `Report`) | Motorun girdi ve çıktı tipi bu `Mesh` olacak. `Report`: kabuklar (`shells`), açık kenarlar, delikler, ters kabuklar ve `is_print_ready()`. |
| `mesh-repair` | Temizlik, çatlak dikme, yön düzeltme, delik kapatma | Destekten önce "Mesh Validation" adımı. Bozuk mesh'e destek üretilmez, önce onarım önerilir. |
| `nesting` | Tabla dizimi. Parçalar yalnızca Z ekseninde döner; her parça `bounds.min.z` tabana gelecek şekilde konur. Ayak izi, **tüm üçgenlerin** üstten izdüşümünün 0,25 mm'lik ızgarada rasterleştirilmesiyle bulunur. 2026-12-18 itibarıyla tek tabla dizer; sığmayan adetleri `Layout::unplaced` ile bildirir. | Destek ve raft üçgenleri parçanın mesh'ine katılırsa ayak izine kendiliğinden girer. Destek alanının dizimde hesaba katılması için ek kod gerekmez (bkz. mimari §9). |
| `raster` | Küçük bir CPU renderer: önizleme ve Gezgin simgesi | Katman rasterleştirme değil; ama derinlik tamponlu üçgen çizim kodu fikir olarak örnek olabilir. |
| `app` | egui + wgpu masaüstü uygulaması. Ekranlar: ana menü, Görüntüle ve onar, Tabla dizimi. Hata kenarlarını renkli çizgi olarak çizer. | İleride destek önizlemesi ve elle düzenleme için kullanılacak. Şu an başka ajanlar bu crate'te çalışıyor; motor arayüzden bağımsız olmalı. |
| `cli` | `hoylu analyze / repair / arrange / update / thumb` | Motor önce CLI'dan sınanabilir (`hoylu support …`), arayüze sonra bağlanır. |
| `thumbnailer` | Windows Gezgini simge eklentisi (DLL) | İlgisiz. |

Mevcut yapının destek motoru için güçlü ve eksik yanları:

- **Var:**
  - Hızlı STL I/O; bit düzeyinde aynı köşeleri birleştiren indeksli mesh.
  - Topoloji ve kabuk analizi. Kabukların birbirine girmesi hata sayılmıyor, bu yüzden desteklerin modele gömülmesi (penetrasyon) mevcut analizle uyumlu.
  - `rayon` ile paralellik ve raster tabanlı tabla dizimi.
  - `serde`/`serde_json` (profil dosyaları için hazır).
  - `cargo deny` lisans politikası (`deny.toml`).
- **Yok:**
  - Uzamsal indeks (BVH), ışın izleme ve noktanın mesh'e en yakın mesafesi.
  - Katman dilimleme ve 2B görüntü işlemleri (bağlı bileşen, uzaklık dönüşümü).
  - Yüzey eğriliği, yerel kalınlık ve simetri analizi.
  - Parametrik geometri üretimi (silindir, koni, raft).
  - Yazıcı ve reçine profilleri.

Önemli bir varsayım değişikliği de var. Proje şimdiye kadar "dosyalar hazır desteklenmiş gelir; Hoylu destek üretmez ve parçayı X/Y'de döndürmez" varsayımıyla geliştirildi. Destek motoru bu varsayımı yalnızca motorun kendi akışı için değiştirir. Tabla dizimi yine yalnızca Z ekseninde döndürür. Parçanın baskı açısını destek aşaması belirler; dizim aşaması bunu bozmaz.

## 3. Reçine baskının fiziği (destek kararlarını belirleyen etkenler)

Alttan pozlamalı MSLA/DLP yazıcılarda her katman, tank tabanındaki film ile bir önceki katman arasında kürlenir. Sonra tabla kalkar ve katman filmden ayrılır (peel).

- **Ayrılma kuvveti.**
  - Kuvvet katmanın kesit alanıyla artar. "Auto-support" makalesinin özeti tam olarak bunu söylüyor ve mevcut destek üreticilerinin bunu çoğunlukla göz ardı ettiğini belirtiyor. **[Özet]**
  - Formlabs'in kuyumculuk raporu da büyük düz yüzeylerin tablaya paralel basılmasının büyük ayrılma kuvveti ve "massive" destek gerektirdiğini, çözümün yüzeyi açılı basmak olduğunu söylüyor. **[Kaynak]**
- **Adacıklar (islands) ve yerel minimumlar.**
  - Bir katmanda, altındaki katmanla hiç bağlantısı olmayan bölge kürlenince tankta yüzer ve sonraki baskıları kirletir. Formlabs raporu bunu "local minima and islands" diye anlatır. **[Kaynak]**
  - Clever Support makalesi üç tür overhang tanımlar: **nokta overhang** (komşularının hepsi daha yüksek olan köşe, yani yerel minimum), **yüz overhang** ve **kenar overhang** (kritik açının üstünde). **[Kaynak]**
- **Kendi kendini taşıma.**
  - Bir katman, bir önceki katmandan ancak sınırlı bir mesafe taşabilir.
  - PrusaSlicer bu mesafeyi "peninsula" (yarımada) kavramıyla modeller: önceki katmandan 1,5 mm'den uzak ve 2 mm'den geniş taşma, ada gibi desteklenir. Bunlar PrusaSlicer'ın varsayılanlarıdır ve kendi kodlarında bile "doğrulanmamış değer" notları var. **[Kaynak]**
- **Reçine tuzakları ve vantuzlar (suction cups).** Kapalı ya da çanak biçimli hacimler reçine tutar veya vakum yapar. Formlabs bu yüzden açıklığın tanka doğru bakmasını önerir. UVtools bunları ayrı sorun türleri olarak bulur. **[Kaynak]**
- **İnceden kalına geçiş.** İnce bir tırnak (prong) kalın bir bölüme bağlanırken çekme ve büzülme olur. Formlabs bunu yönlendirmeyle azaltmayı önerir. **[Kaynak]**
- **Yeşil durum.** Baskıdan çıkan parça tam kürlenmemiştir. Dökülebilir (castable) reçineler bu durumda daha yumuşaktır, söküm sırasında yüzey zarar görebilir. **[Kaynak: Formlabs]**

## 4. İncelenen açık kaynak projeler

### 4.1 PrusaSlicer SLA modülü (sürüm 2.9.8, 2026-12-10, AGPL-3.0)

Kaynak: `src/libslic3r/SLA/`, `src/libslic3r/BranchingTree/` ve `SLAPrintSteps.cpp`. Lisans GitHub API'den doğrulandı: AGPL-3.0. **[Kaynak]**

**İşlem sırası (`SLAPrintSteps`):** hollowing ve delik delme → modeli dilimleme → destek noktaları → destek ağacı → ped (raft) → desteklerin dilimlenmesi → rasterleştirme. Yönlendirme ayrı bir araçtır (`Rotfinder`).

**Destek noktası üretimi.** 2.9.1'de baştan yazıldı; `SupportPointGenerator.cpp` ve `SupportIslands/*`. **[Kaynak]**

1. Model katmanlara dilimlenir (çokgen, `ExPolygons`). Her katmandaki parça (`LayerPart`), alt ve üst katmandaki temas ettiği parçalara bağlanır (`prev_parts`, `next_parts`).
2. Altında parça olmayan parça **adacıktır**. Adacık, biçimine göre örneklenir (`uniform_support_island`):
   - **Küçük adacık:** kütle merkezine tek nokta.
   - **Orta büyüklükte adacık:** Voronoi diyagramının en uzun yolu üzerinde iki nokta.
   - **İnce (çizgi gibi) adacık:** orta eksen (medial axis) boyunca aralıklı noktalar.
   - **Kalın adacık:** dış hat boyunca ve iç bölgede aralıklı noktalar.

   Eşikler uç çapından türetilir. Örneğin 0,4 mm uç için tek noktayla taşınan en uzun yol ≈ 1,65 mm, iki noktayla ≈ 6,5 mm. Kodda bu katsayıların deneylerden tahmin edildiği ve "not verified values" olduğu yazıyor.
3. Adacık olmayan parçada önceki katmandan taşan dış hat 2 mm aralıkla örneklenir. Bir örnek, etkin bir destek noktasının **etki yarıçapı** içinde değilse yeni nokta eklenir.
4. Etki yarıçapı noktanın yüksekliğiyle büyür. Bu bir **destek eğrisidir**: (0 mm → 3,2 mm), (3,9 mm → 4 mm), (15 mm → 5 mm), (40 mm → 6 mm). Yoğunluk ayarı bu yarıçapı ölçekler.
5. Çok küçük parçalar (sınırlayan küre yarıçapı < 0,2 mm) baştan elenir.
6. Kullanıcının elle eklediği "kalıcı" noktalar korunur ve çevrelerindeki otomatik yoğunluk ona göre azaltılır.
7. Noktalar yukarı ve aşağı ışın atılarak mesh yüzeyine oturtulur (`move_on_mesh_surface`).

**Destek ağacı.** İki strateji var. **[Kaynak]**

- **Default (`DefaultSupportTree`):**
  - **Uç (pinhead):** ön yarıçap, arka yarıçap, genişlik ve modele gömülme derinliği (penetration) var. Arayüz varsayılanları: ön çap 0,4 mm, gömülme 0,2 mm, genişlik 1 mm.
  - **Taşıma:** sütunlar (pillar) tabana iner. Sütunlar arası köprüler 45°'dir; en uzun köprü 15 mm, en uzun sütun bağlantısı 10 mm, bir sütunda en fazla 3 köprü olur.
  - **Taban:** sütun tabanı koni biçimindedir (4 mm çap, 1 mm yükseklik). Nesne tabladan 5 mm yükseltilir; modelle güvenlik mesafesi 0,5 mm'dir.
  - **Çarpışma ve modele bağlanma:** ışın izleme ve AABB ağacıyla kontrol edilir. Tabana inemeyen dal "anchor" ile modelin kendisine bağlanabilir; bunun için modelin taşıyabileceği en fazla yük ayarı var.
- **Branching (`BranchingTree` + `BranchingTreeSLA`):**
  - Destek noktaları, mesh üstündeki örnek noktalar ve tabla örnekleri tek bir nokta bulutunda tutulur. Noktalar en yüksekten başlayarak öncelik kuyruğuyla işlenir.
  - Her noktanın **destek konisi** (en büyük eğim 45°) içinde ulaşılabilen en yakın K komşusu bulunur. İki dal Y biçiminde bir birleşme noktasında birleşir ya da tablaya veya modele bağlanır.
  - Dal çapı taşıdığı toplam dal uzunluğuyla ("weight") büyür; yayılma katsayısı ayarlanabilir. En uzun dal varsayılan olarak 5 mm'dir.
  - Bu, Clever Support'un açgözlü koni birleştirmesinin bir uyarlamasıdır (bkz. §6.1).

**Ped (`Pad`):** sütun tabanlarının içbükey zarfından taban plakası üretilir (duvar 2 mm, kenar payı 1,6 mm, birleştirme mesafesi 50 mm). **[Kaynak]**

**Kuyumculuk için değerlendirme:**

- **Güçlü yanları:**
  - Adacık ve yarımada ayrımı olgun.
  - Voronoi ve orta eksenle ince geometriyi örnekleme, kuyumculuğun ince tel ve tırnak geometrisine çok uygun.
  - Kalıcı (elle eklenmiş) noktaları koruyarak yeniden üretme var.
  - Çarpışma kontrolü ışınla yapılıyor.
- **Zayıf yanları:**
  - Yüzey görünürlüğü, dekoratif yüzey, taş yuvası, söküm erişimi ve simetri kavramı yok.
  - Mekanik model yok, sabit eğriler var; sabitler 0,4 mm uç ve Prusa yazıcısı için deneysel.
  - Ağaç modele bağlanabiliyor; kuyumculukta bu çoğunlukla istenmez, çünkü iz bırakır.
  - Kod büyük ve CGAL/Boost/Eigen/libigl'e bağlı.
- **Bizim için sonuç:** fikirler yol gösterici, kod değil. Üstelik AGPL lisanslı (bkz. §7).

### 4.2 UVtools (AGPL-3.0)

Dilimlenmiş katman görüntüleri üzerinde çalışan bir analiz ve onarım aracı (C#). Destek üretmez, sorunları bulur ve onarır. **[Kaynak: README ve `UVtools.Core/Layers`]**

- **Bulduğu sorunlar:** adacık, overhang, reçine tuzağı, vantuz, tabla sınırına değme, baskı yüksekliği, boş katman.
- **Adacık ayarları** (`IslandDetectionConfiguration`):
  - Çapraz komşuluk varsayılan olarak kapalı (4-bağlantı).
  - Bir adacığın "desteklenmiş" sayılması için altında en az 10 piksel ya da adacık alanının 0,25 katı kadar piksel gerekir.
  - "Enhanced detection" adacık ile overhang analizini birleştirerek yanlış alarmları azaltır.
- **Katman mekanik analizi** (`LayerMechanicalAnalysis`): her katman geçişinde kesit alanının değişimini ve ağırlık merkezinin kaymasını ölçer, bunlardan bir risk puanı üretir. Belgede açıkça yazdığı gibi bu puan **dosyaya göre görecelidir, baskı hatası tahmini değildir**.
- **Bizim için sonuç:** "Son katman doğrulaması" adımı UVtools'un yaptığı işin (pikselde adacık ve alan analizi) bağımsız bir uygulaması olmalı. Mekanik risk puanı da aynı dürüstlükle "göreli uyarı" olarak sunulmalı.

### 4.3 Diğer araçlar (kapalı kaynak, yalnızca terim ve özellik referansı)

- **Autodesk Meshmixer:** Schmidt ve Umetani'nin dallanan destekleri; sonradan SLA'ya genişletildi (RAPID 2015 özeti). **[Özet]**
- **Formlabs PreForm:** otomatik destek, yoğunluk ve temas noktası boyutu; temas noktası 0,3 mm'ye kadar küçülür. **[Kaynak: Formlabs raporu]**
- **Materialise Magics, Lychee, Chitubox:** kuyumculukta yaygın. Kodlarına erişim yok, yalnızca kullanıcı deneyimi referansı olarak anılır. Kullanıcı şu an delik doldurmada Magics'i referans alıyor.

## 5. Kuyumculuğa özgü gereksinimler ve pratik

### 5.1 Kaynaklardan derlenen kurallar

| Kural | Kaynak | Not |
|---|---|---|
| Adacıklar desteklenmeli; her katman tabladan modelin ucuna kadar izlenebilmeli. | Formlabs 2017 | **[Kaynak]** |
| Temas noktası 0,3 mm'ye kadar küçültülebilir. Küçük temas detayı saklamaz ama daha az taşır. | Formlabs 2017 | **[Kaynak]** Form 2 (lazer SLA) için. MSLA için doğrulanmalı. |
| Yüzük, gövdenin (shank) altına tek büyük destekle de basılabilir; bu, temizliği kolaylaştırır. | Formlabs 2017 | **[Kaynak]** |
| Büyük düz yüzeyler tablaya paralel basılmamalı, açılı basılmalı. | Formlabs 2017 | **[Kaynak]** |
| İçi boş biçimlerde açıklık tanka doğru bakmalı (reçine tuzağı). | Formlabs 2017 | **[Kaynak]** |
| En küçük duvar ve tırnak kalınlığı 0,5 mm (görsel ve dökümlük). Delik çapı en az 0,5 mm. | Formlabs 2017 | **[Kaynak]** Tasarım kuralı. Motor bunları "ince bölge" eşiği olarak kullanabilir. |
| Dökülebilir reçinede yüzük dik basılabilir (daha az temas); diğer modeller 30–45° açıyla. | Formlabs (arama özeti) | **[Özet]** |
| Yüzükte: raft, ortada kalın bir ana destek (dökümde de kullanıldığı için kalın), çevresinde ince destekler, dış kenar ve yanlarda destek. İç yüzeyde en az destek; çok destek biçimi bozar. | Phrozen 2021 | **[Kaynak]** |
| Küpe: yaklaşık 45° eğik; destek yalnızca arka yüzde ve yalnızca dikey. | Phrozen 2021 | **[Kaynak]** |
| Kolye ucu: ortadan kalın bir destek ve yanlarda destekler; ince desenlerde destek yalnızca orta parçaya. | Phrozen 2021 | **[Kaynak]** |
| Destek gövdenin dış alt kısmına konmalı; iç yüzeyde zımpara yüzük ölçüsünü değiştirir. | iFUN3d | **[Özet]** Phrozen ile kısmen çelişiyor. |
| Fazla kürleme dökülebilir reçineyi kırılgan yapar; döküm yolluğu (sprue) yeri dökümcüyle konuşulmalı. | iFUN3d, Formlabs | **[Kaynak/Özet]** Destek ve yolluk yerleri çakışmamalı. |

### 5.2 Kuyumculuğun genel dilimleyiciden farkı

- **Dekoratif yüzey bilgisi.** Desteğin nereye konmayacağı, nereye konacağından daha önemli. Taş yuvası, tırnak, gravür, mıhlama (pavé) alanı ve dış görünen yüzeyler yasak bölgedir. Mesh bu bilgiyi taşımaz, bu yüzden üç kaynaktan gelmeli:
  - geometrik sezgiler: eğrilik, ince bölge, yüzüğün iç ve dış yüzü,
  - operatörün işaretlemesi: yasak ve zorunlu bölgeler,
  - ileride veri setinden öğrenilen kurallar.
- **Söküm ve tesviye maliyeti.** Her temas noktası bir tesviye işi demek. En az destek sayısı ile baskı güvenilirliği arasındaki denge, genel dilimleyiciye göre daha az destek yönünde.
- **Döküm.** Destek izleri döküm öncesi temizlenir. Ana destek ile döküm yolluğu ilişkisi (Phrozen'in "dökümde kullanılan kalın destek" notu) operatörle netleşmeli.
- **Ölçek.** Parçalar küçük (yüzük ~20–25 mm). İnce detay piksel boyutuna yakın: 25–50 µm piksel, 25–50 µm katman. Bu, katman analizinin piksel çözünürlüğünde yapılmasını hem mümkün hem gerekli kılar.
- **Simetri.** Yüzük ve küpe çoğunlukla simetrik. Simetrik destek düzeni hem görsel hem mekanik dengedir; ama güvenilirlikten sonra gelir (kullanıcı gereksinimi).

### 5.3 Operatörlerle netleştirilmesi gereken çelişkiler **[Varsayım]**

1. Yüzükte destek iç yüzeye mi, dış alt kısma mı, yoksa ikisine birden mi konmalı? Bu, kullandıkları reçineye ve yüzük tipine (düz alyans, tek taş, mıhlama) göre değişiyor mu?
2. Yüzük dik mi, açılı mı basılıyor? Açı sabit mi, modele göre mi seçiliyor?
3. Raft kullanılıyor mu? Kalın ana destek yolluk görevi görüyor mu?
4. Söküm nasıl yapılıyor: kesici pense, koparma ya da kürlemeden önce veya sonra? Kopma bölgesi modelden ne kadar uzakta isteniyor (yüzeyde küçük bir çıkıntı kalması tercih edilir mi)?
5. NovaFab hazır desteklenmiş STL'yi kendi desteğini eklemeden ve konumları koruyarak alıyor mu? (Proje notlarında açık konu olarak duruyor.)

## 6. Akademik çalışmalar ve algoritmalar

### 6.1 Clever Support (Vanek, Galicia, Benes; Computer Graphics Forum 33(5), SGP 2014)

Makale metninden okundu. **[Kaynak]**

1. **Yönlendirme.** Model, destek gerektiren alanı en aza indiren konuma döndürülür (Alexander ve ark. 1998 yöntemi). Yazarlar en küçük destek alanının en kısa destek yapısına götürmediğini de gösteriyor (50 rastgele konum deneyi).
2. **Overhang tespiti.**
   - Nokta overhang: tüm komşuları daha yüksek olan köşe.
   - Yüz overhang: yüz düzlemi ile baskı yönü arasındaki açı kritik açı αc'yi aşan yüz.
   - Kenar overhang: komşu yüz normallerinin ortalamasıyla aynı tanım.

   Yüzler ve kenarlar yazıcı çözünürlüğüyle ilişkili bir aralıkla örneklenir. FDM'de 0,25 mm kullanılmış; örnekleme taramalı (scanline) rasterleştirmeyle yapılıyor.
3. **Ağaç.** Problem, noktaların bağlı oldukları destek konilerinin içinde kalma kısıtıyla bir 3B Öklid Steiner ağacıdır; bu sınıf NP-zordur. Bu yüzden açgözlü bir sezgi kullanılır:
   - noktalar yukarıdan aşağı sıralanır,
   - her noktanın konisi için diğer konilerle ya da mesh'le en yakın kesişim bulunur,
   - kesişim koniyle ise iki dal orada birleşir ve yeni nokta listeye girer,
   - mesh ya da zeminle ise dal oraya bağlanır.

   Koni–mesh kesişimi GPU derinlik tamponuyla hesaplanıyor.
4. **Geometri.** Çubuk çapı uzunluk ve açıyla artar: `d = k · l · α`, `k = 0,0015`. Bu değer MakerBot'ta 108 test baskısıyla bulunmuş. Çap dalın tepesinde ince, dibinde kalın.
5. **Sonuçlar ve sınırlar.**
   - Sonuçlar: baskı süresinde ortalama %29,4, malzemede %40,5 tasarruf (Makerware ve Meshmixer'a göre).
   - Yazarların kendi belirttiği sınır 1: **yapısal analiz yok**; çubuğun parçanın ağırlığını ve kesme kuvvetini taşıyıp taşımadığı değerlendirilmiyor.
   - Sınır 2: kritik açı, örnekleme aralığı ve çap yazıcıya özgü.
   - Sınır 3: deneyler yalnızca FDM (MakerBot Replicator 2).
   - **Bizim için sonuç:** ağaç kurma adımı için doğru temel. Parametreler kuyumculuk reçinesi için yeniden kalibre edilmeli. Mekanik kontrol ayrıca eklenmeli.

### 6.2 Diğer çalışmalar

| Çalışma | İçerik | Bizim için değeri |
|---|---|---|
| Schmidt ve Umetani, "Branching Support Structures for 3D Printing", SIGGRAPH 2014 Talks (Autodesk Research) **[Özet]** | Destek noktalarından başlayıp yazıcının en küçük eğim açısını kısıt alan dallanan direkler. Örnekte üreticinin desteğine göre %75 daha az malzeme. Meshmixer'da. | Ağaç desteğinin pratikte işe yaradığını gösteriyor. SLA uzantısı RAPID 2015'te. |
| Dumas, Hergel, Lefebvre, "Bridging the Gap: Automated Steady Scaffoldings for 3D Printing", ACM TOG 33(4), 2014 **[Özet]** | Ağaç yerine iki ucu sütunlu köprüler; daha kararlı. FDM için. | Uzun ve ince parçalarda (bileklik, kolye zinciri) çapraz bağ (cross bracing) fikrine kaynak. |
| Zhang, Le, Panotopoulou, Whiting, Wang, "Perceptual Models of Preference in 3D Printing Direction", ACM TOG 34(6), 2015 **[Özet]** | Destek sökülünce temas noktasında kalıntı kalır. Bu yüzden destek, algısal olarak önemli bölgelerden uzak tutulacak şekilde yön seçilir. Ölçütler: destek alanı, görsel belirginlik (saliency), tercih edilen bakış açısı, pürüzsüzlüğün korunması. | Yüzey kalitesi ölçütü ve yön optimizasyonu için doğrudan ilgili. Öğrenmeli kısmı yerine açık kurallı bir sürümü kullanılabilir. |
| "Auto-support: traction force constrained support structures optimization for bottom-up vat photopolymerization" **[Özet]** | Ayrılma kuvveti katman kesit alanına bağlı. Destek optimizasyonu bu kuvvet kısıtıyla yapılıyor. | Mekanik modelin dayanağı. Yazar ve dergi bilgisi doğrulanamadı; tam metin okunmadan formül alınmamalı. |
| DTU, "Towards Scarless Support Removal in Vat Photopolymerization", Procedia CIRP **[Özet]** | 45°'den küçük eğimli kenar ve overhang'larda destek optimizasyonu; parçanın erken sökülmesi ölçü doğruluğunu artırıyor. | Söküm ve iz ölçütleri için deney tasarımı örneği. |
| Podolak ve ark., "A Planar-Reflective Symmetry Transform for 3D Shapes", ACM TOG 25(3), 2006 **[Özet]** | Tüm düzlemler için sürekli bir yansıma simetrisi ölçüsü; Monte Carlo örnekleme ve yerel iyileştirme. | Simetri düzlemi tespiti (Faz 3). |
| Shapira, Shamir, Cohen-Or, "Consistent Mesh Partitioning and Skeletonisation using the Shape Diameter Function", Visual Computer 24(4), 2008 **[Özet]** | Yüzeydeki her nokta için yerel hacim çapı (SDF): içe doğru ışın konisi. | Mesh üzerinde yerel kalınlık; ince tel, tırnak ve kenar tespiti. |
| Hildebrand ve Rüegsegger, "A new method for the model-independent assessment of thickness in three-dimensional images", J. Microscopy 185(1), 1997 **[Özet]** | Yerel kalınlık: noktayı içeren ve yapının içinde kalan en büyük kürenin çapı; Öklid uzaklık dönüşümüyle hesaplanır. | Piksel/voksel tabanlı kalınlık; katman analizinde ince bölge tespiti. |
| Bridson 2007 (hızlı Poisson disk örnekleme); Yuksel 2015 (örnek eleme ile Poisson disk) **[Literatür]** | Düzenli ama rastgele görünen aday noktalar. | Aday üretimi. Deterministik olması için sabit tohumlu eleme tercih edilir. |
| Felzenszwalb ve Huttenlocher, "Distance Transforms of Sampled Functions" 2012 **[Literatür]** | Doğrusal zamanda tam Öklid uzaklık dönüşümü. | Katman maskelerinde "önceki katmana uzaklık" ve kalınlık hesabı. |
| Meyer, Desbrun, Schröder, Barr 2003 (ayrık diferansiyel geometri operatörleri) **[Literatür]** | Üçgen mesh üzerinde ortalama ve Gauss eğriliği. | Eğrilik ölçütü. |
| Mitra, Guibas, Pauly 2006 (kısmi ve yaklaşık simetri) **[Literatür, bu oturumda bulunamadı]** | Dönüşüm uzayında oylama ile kısmi simetriler. | Yüzük başı gibi kısmi simetriler için ileri aşama. |

### 6.3 Algoritmaların karşılaştırması ve öneri

Değerlendirme ölçütleri: kuyumculuğa uygunluk, karmaşıklık, açıklanabilirlik, bağımlılık ve hangi fazda kullanılacağı.

| Algoritma | Ne için | Artı | Eksi | Öneri ve faz |
|---|---|---|---|---|
| **Katman tabanlı adacık tespiti (piksel)** | Desteksiz başlayan bölgeler | Yazıcının gerçekte pozladığı şeyi modeller. Basit, paralel, bağımlılıksız. UVtools aynı yaklaşımı kullanır. | Çözünürlüğe bağlı bellek. Sonuç piksel hassasiyetinde. | **Kullan, Faz 2.** Ana analiz yöntemi. |
| Katman tabanlı adacık tespiti (çokgen) | Aynı iş | Kesin geometri. PrusaSlicer bunu kullanır. | Çokgen kesme kütüphanesi gerekir (bkz. §8); dejenere durumlar zor. | Gerekirse Faz 3'te, ince adacık örneklemesi için. |
| **Yerel minimum (köşe)** | Nokta overhang | Kesin ve ucuz. Clever Support'taki "nokta overhang". | Gürültülü mesh'te fazla aday üretir. Komşuluk yarıçapıyla filtrelenmeli. | **Kullan, Faz 2.** Adacıkların 3B konumunu kesinleştirir. |
| **Overhang (yüz açısı)** | Eğimli alt yüzeyler | Kesin ve ucuz. | Yalnız başına adacık ve yarımada mesafesini görmez. | **Kullan, Faz 2.** Katman analiziyle birlikte. |
| **Mesh dilimleme** | Katman geometrisi | Hem analiz hem son doğrulama için tek kod. | Rasterleştirme hızına dikkat. | **Kullan, Faz 2** (raster çıktılı). |
| Voronoi diyagramı | Dengeli dağılım; ince adacık ekseni | PrusaSlicer'ın ince ve orta adacık örneklemesi. | Kütüphane veya karmaşık kod; çokgen girdi ister. | Faz 3. Piksel yaklaşımında uzaklık dönüşümünün sırtı (ridge) aynı işi görür. |
| **Medial axis** | İnce geometrinin ekseni | İnce tel ve tırnakta doğru destek yeri. | Gürültüye hassas; budama gerekir. | **Kullan, Faz 2** (piksel tabanlı iskelet). Mesh tabanlısı Faz 3. |
| **Poisson disk örnekleme** | Düzenli aday noktalar | Eşit aralık, deterministik yapılabilir. | Tek başına örtüyü garanti etmez. | **Kullan, Faz 2** (aday üretimi). |
| **Kütle merkezi** | Küçük adacık | Basit ve doğru. | Kütle merkezi adacığın dışına düşebilir. | **Kullan, Faz 2**, ama "adacık içinde en yakın nokta"ya oturtulmalı. |
| Yansıma simetrisi tespiti | Simetrik yerleşim | Yüzük ve küpede güçlü sinyal. | Kısmi simetrilerde yanılabilir. | Faz 3. PCA adayları, yansıma hatası ölçümü ve yerel iyileştirme. |
| **BVH** | Hızlı ışın ve mesafe sorguları | Her şeyin temeli. | Kendi yazımı test ister. | **Kullan, Faz 2** (bkz. §8). |
| **Işın izleme** | Yüzeye oturtma, erişilebilirlik, SDF | BVH ile hızlı. | Kenarlardan kaçan ışınlar; yedek olarak en yakın nokta. | **Kullan, Faz 2.** |
| **Çarpışma tespiti** | Destek gövdesi modele çarpmasın | Kapsül (silindir ve küre) ile mesh mesafesi yeterli. | Çok sayıda segmentte maliyet. | **Kullan, Faz 2.** |
| **Açgözlü küme örtüsü** | Gereksiz destekleri elemek | Hızlı, açıklanabilir; ln(n) yaklaşım garantisi var. **[Literatür]** | Optimal değil. | **Kullan, Faz 2**, ardından ters eleme ve takas ile yerel iyileştirme. |
| Tam sayılı programlama (ILP) | Örtünün optimumu | Kalite ölçüsü olarak referans. | Çözücü bağımlılığı; büyük modelde yavaş. | Yalnızca testlerde küçük vakalar için kıyas. Üründe değil. |
| **Steiner ağacı (açgözlü koni birleştirme)** | Ortak taşıyıcı gövde | Clever Support ve PrusaSlicer'da kanıtlanmış; malzeme tasarrufu. | Birleşme noktaları sökümü zorlaştırabilir; ağır dal tek noktaya yük bindirir. | Faz 2 sonu (basit) ve Faz 3 (sökülebilirlik kısıtlarıyla). |
| Erişilebilirlik analizi | Pense erişimi, söküm yönü | Kuyumculuğa özgü değer. | Tanımı operatöre bağlı. | Faz 3. Kontak çevresinde boş koni testi. |
| **Yerel kalınlık (SDF ve piksel)** | İnce ve hassas bölgeler | Yasak bölge sezgisi; uç çapı seçimi. | SDF çok ışın ister. | **Kullan, Faz 2** (basit SDF), Faz 3 (koni ışın). |
| Yüzey eğriliği | Yüzey özelliği | Gravür, kenar ve sırt tespiti. | Mesh kalitesine hassas. | Faz 3. |
| Çok amaçlı optimizasyon | Kriter dengesi | Tek ağırlıklı toplam, açıklanabilir. | Ağırlıklar kalibrasyon ister. | **Kullan, Faz 2** (normalize ağırlıklı toplam ve sert kısıtlar). Pareto analizi gerekmez. |

## 7. Lisans değerlendirmesi

Bu bölüm hukuki görüş değildir. Riskleri sade biçimde özetler.

- **Hoylu:** GPL-3.0-or-later. Ticari satışa izin verir, ama dağıtılan programın kaynağının da aynı lisansla verilmesini şart koşar.
- **PrusaSlicer ve UVtools:** AGPL-3.0. GPLv3 ile AGPLv3 birbirine bağlanabilir (iki lisansın 13. maddesi). Ama kopyalanan AGPL kodu AGPL olarak kalır. AGPL'nin ek şartı ağ üzerinden kullanımda da kaynak verme yükümlülüğüdür.
  - **Risk:** bir gün kapalı kaynak bir sürüm ya da sunucuda çalışan bir hizmet düşünülürse, AGPL kod parçaları bunu engeller. İleride projenin lisansını değiştirme esnekliği de kaybolur.
  - **Öneri:**
    - PrusaSlicer ve UVtools kodu **kopyalanmaz** ve **satır satır Rust'a taşınmaz**.
    - Bu belgedeki tarifler ve makaleler temel alınarak bağımsız implementasyon yapılır.
    - Kodun yapısı ve isimleri de taklit edilmez.
    - Sayısal sabitler (ör. PrusaSlicer'ın destek eğrisi) "doğrulanmış" kabul edilmez. Kendi kalibrasyonumuzla belirlenir, profilde kaynağıyla birlikte tutulur.
- **Makaleler:** algoritma fikirleri telif kapsamında değildir, metin ve şekiller öyledir. Patent riski ayrıca vardır. Örneğin arama sonuçlarında destek yapılarıyla ilgili ABD patentleri çıktı: "Adaptive supports for 3D printing" (US 9688024), "Optimizing support structures for additive manufacturing" (US 11314231), "Building and attaching support structures for 3D printing" (US 10775770, US 11513495). Sahipleri ve kapsamları incelenmedi. Ticari kullanımdan önce patent taraması önerilir. **[Varsayım: bu çalışmada patent taraması yapılmadı]**
- **Rust bağımlılıkları:** `deny.toml` GPL ile uyumlu izin verilenleri listeler (MIT, Apache-2.0, BSD, BSL-1.0, MPL-2.0 vb.). §8'deki adayların hepsi bu listede.

## 8. Rust ekosistemi

crates.io API'sinden 2026-12-18'de okundu. **[Kaynak]**

| Crate | Sürüm | Lisans | Son güncelleme | Değerlendirme | Öneri |
|---|---|---|---|---|---|
| `glam` | 0.34.3 | MIT/Apache-2.0 | 2026-11 | Workspace'te zaten kullanılıyor. | **Kullanmaya devam.** |
| `rayon` | 1.12.0 | MIT/Apache-2.0 | 2026-04 | Zaten var. | **Kullanmaya devam.** |
| `serde` / `serde_json` | – | MIT/Apache-2.0 | – | Zaten var. Profil ve rapor dosyaları için. | **Kullan.** |
| `nalgebra` | 0.35.0 | Apache-2.0 | 2026-05 | Güçlü ama glam ile çift matematik tipi demek. Bizim ihtiyacımız 3×3 PCA ve küçük doğrusal sistemler; glam ile çözülür. | Ekleme. |
| `parry3d` | 0.31.1 | Apache-2.0 | 2026-09 | Olgun çarpışma ve ışın kütüphanesi. Ama: 0.31'de `glamx` üzerinden **glam 0.33** ve nalgebra 0.35'e bağlı (workspace glam 0.34'te → iki glam sürümü). Bir sürümde 0.31.0 geri çekildi ve API değişiyor. | **Şimdilik ekleme.** İhtiyacımız birkaç sorgu (ışın, en yakın nokta, kapsül mesafesi), kendi BVH'ımızla karşılanabilir. Çarpışma ihtiyacı büyürse yeniden değerlendirilir. |
| `bvh` | 0.13.0 | MIT | 2026-10 | SAH'lı BVH; nalgebra tabanlı. | Ekleme (aynı tip sorunu). |
| `rstar` | 0.14.0 | MIT/Apache-2.0 | 2026-11 | R*-ağacı; nokta ve kutu sorguları. | Gerekirse, aday noktalarının komşuluk sorguları için. Basit ızgara (hash grid) genelde yeterli. |
| `kiddo` | 6.4.0 | MIT/Apache-2.0 | 2026-12 | Hızlı k-d ağacı. | Gerekirse, rstar yerine. Faz 2'de ızgarayla başlanır. |
| `spade` | 2.15.1 | MIT/Apache-2.0 | 2026-03 | Kısıtlı Delaunay ve Voronoi. Saf Rust. | Faz 3'te çokgen tabanlı ince adacık örneklemesi gerekirse. |
| `i_overlay` | 9.3.0 | MIT/Apache-2.0 | 2026-12 | Saf Rust 2B çokgen boolean işlemleri; aktif. | Çokgen yoluna geçilirse **ilk tercih.** |
| `clipper2` | 0.6.1 | MIT/Apache-2.0 | 2026-11 | C++ Clipper2'nin bağlaması (`clipper2c-sys`). Windows çapraz derlemesinde (cargo-xwin) C++ derleyici gerektirir. | Tercih edilmez; `i_overlay` saf Rust. |
| `geo` | 0.34.0 | MIT/Apache-2.0 | 2026-11 | Coğrafi odaklı, ağır. | Ekleme. |
| `good_lp` | 1.16.0 | MIT | 2026-12 | Doğrusal ve tam sayılı programlama arayüzü. Çözücü seçimi özellik (feature) ile: `microlp` saf Rust; `highs`, `coin_cbc` C/C++. | Yalnızca test ve kıyas aracı olarak, `microlp` ile. Üründe değil. |
| `stl_io` | 0.11.1 | MIT | 2026-12 | Projenin kendi STL okuyucusu daha hızlı ve zaten var. | Ekleme. |

Sonuç: Faz 2 için **yeni dış bağımlılık gerekmiyor.** BVH, katman rasterleştirme, bağlı bileşen ve uzaklık dönüşümü projede yazılır; her biri birkaç yüz satır, iyi bilinen algoritmalar. Bu, Windows çapraz derlemesini ve lisans denetimini sade tutar.

## 9. Doğrulanmamış varsayımlar listesi

1. Piksel tabanlı adacık analizinin, yazıcı pikseliyle aynı çözünürlükte yeterli doğrulukta olduğu. İnce tellerde 2 kat ince örnekleme gerekebilir.
2. Destek etki yarıçapının yükseklikle büyüdüğü (PrusaSlicer'ın modeli) ve bunun kuyumculuk reçinelerine uyarlanabileceği.
3. Ayrılma kuvvetinin kesit alanıyla orantılı modellenmesinin yeterli olduğu. Ayrıca emme (suction) ve reçine akışı var.
4. Uç çapı ve temas alanı ile taşıma kapasitesi arasında basit bir ilişki olduğu. Kalibrasyon baskısı şart.
5. Yüzüğün ekseninin PCA ile güvenilir bulunabileceği. Tek taş ve büyük başlı yüzüklerde test edilmeli.
6. Dekoratif yüzeylerin geometrik sezgilerle (yön, eğrilik, kalınlık) yeterince ayırt edilebileceği. Operatör işaretlemesi her zaman gerekli olabilir.
7. NovaFab'ın hazır desteklenmiş STL'yi kendi desteği olmadan dilimleyebildiği ve parça konumunu koruduğu.
8. Simetrik destek düzeninin söküm ve tesviye süresini kısalttığı. Operatör deneyimi bunu söylüyor, ölçülmedi.

## 10. Kaynaklar

- PrusaSlicer kaynak kodu, sürüm 2.9.8: https://github.com/prusa3d/PrusaSlicer (SLA: `src/libslic3r/SLA`, `src/libslic3r/BranchingTree`)
- PrusaSlicer 2.9.1-beta1 sürüm notları (yeni destek noktası üretimi): https://newreleases.io/project/github/prusa3d/PrusaSlicer/release/version_2.9.1-beta1
- Prusa yardım: ağaç destekleri: https://help.prusa3d.com/article/tree-supports_1515
- UVtools: https://github.com/sn4k3/UVtools
- Vanek, Galicia, Benes, "Clever Support", CGF 2014: https://www.cs.purdue.edu/homes/bbenes/papers/Vanek14SGP.pdf · https://diglib.eg.org/handle/10.1111/v33i5pp117-125
- Schmidt, Umetani, "Branching Support Structures for 3D Printing", 2014: https://research.autodesk.com/publications/branching-support-structures-for-3d-printing
- Dumas, Hergel, Lefebvre, "Bridging the Gap", 2014: https://members.loria.fr/JDumas/publications/scaffoldings/
- Zhang ve ark., "Perceptual Models of Preference in 3D Printing Direction", 2015: https://www.cs.dartmouth.edu/~athina/papers/zhang2015perceptual.pdf
- "Auto-support: traction force constrained support structures optimization for bottom-up vat photopolymerization": https://library.kab.ac.ug/Record/doaj-art-d996463e3f264235838750ee18667f4d
- "Towards Scarless Support Removal in Vat Photopolymerization": https://orbit.dtu.dk/en/publications/towards-scarless-support-removal-in-vat-photopolymerization-addit/
- Podolak ve ark., "A Planar-Reflective Symmetry Transform for 3D Shapes", 2006: https://gfx.cs.princeton.edu/pubs/Podolak_2006_APS/symmpaper.pdf
- Shapira, Shamir, Cohen-Or, Shape Diameter Function, 2008: https://link.springer.com/doi/10.1007/s00371-007-0197-5
- Hildebrand, Rüegsegger, yerel kalınlık, 1997: https://folia.unifr.ch/global/documents/229290
- Formlabs, "Jewelry 3D Printing: Basic Design Parameters, Supports, and Orientation", 2017: https://formlabs-media.formlabs.com/rs/060-UIG-504/images/Jewelry-3D-Printing-Basic-Design-Parameters-Supports-Orientation.pdf
- Formlabs, "Introduction to Casting for 3D Printed Jewelry Patterns": https://formlabs.com/white-papers/introduction-to-casting-for-3d-printed-jewelry-patterns/
- Phrozen, "How to Set Supports for Jewelry 3D Printing", 2021: https://phrozen3d.com/blogs/tutorials/how-to-set-supports-for-jewelry-3d-printing
- iFUN3d, yüzük destek ve döküm notları: https://ifun3d.com/?p=16664
- crates.io API (crate sürümleri ve lisansları): https://crates.io
