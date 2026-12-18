# Kuyumculuk Otomatik Destek Motoru: Yol Haritası

Durum: Faz 1 tamamlandı, onay bekliyor. Tarih: 2026-12-18.

İlgili belgeler: [Araştırma](support-engine-research.md) · [Mimari](support-engine-architecture.md)

## 1. Genel bakış

| Faz | Hedef | Çıktı | Kapı (sonraki faza geçiş şartı) |
|---|---|---|---|
| 1 | Araştırma ve mimari | Bu üç belge | Kullanıcı onayı ve §6'daki soruların cevapları |
| 2 | En küçük çalışan motor (yüzük) | `hoylu support` CLI; model, destek ve rapor dosyaları; testler | İlk test baskısı turunda yüzüklerin baskı başarısı (bkz. §4) |
| 3 | Kuyumculuk optimizasyonu | Simetri, sökülebilirlik, ağaç birleşmesi, yüzey koruma | Veri setinde elle desteklemeye yakın metrikler (bkz. §5) |
| 4 | Entegrasyon ve fiziksel doğrulama | Arayüzde önizleme ve düzenleme, yön optimizasyonu, tabla akışı | Üretimde pilot kullanım |

Her faz kendi başına kullanılabilir bir sonuç bırakır. Mevcut görüntüleme, onarım ve tabla dizimi hiçbir fazda bozulmaz; yeni kod yeni crate'lerde ve yeni CLI alt komutlarında durur.

## 2. Faz 2: En küçük çalışan motor (yüzük)

### 2.1 Kapsam

Dahil:

- Mesh doğrulama (mevcut analiz)
- Yüzük çerçevesi ve yüzey sınıfları, basit kalınlık, yerel minimumlar
- Piksel tabanlı katman analizi: adacık, yarımada, bölge ormanı
- Talep ve aday üretimi, yüzeye oturtma
- Puanlama (yüzey, hacim, ayak izi) ve açgözlü örtü ile ters eleme ve takas
- Destek geometrisi: temas ucu, gömülme, kopma boynu, baş, gövde, taban, raft; dikey ve eğik gövde, iki seviyeli birleşme
- Çarpışma kontrolü, son katman doğrulaması
- Dışa aktarma: `model.stl`, `supports.stl`, `supported.stl`, `report.json`
- Profil dosyası ve başlangıç profili (kalibre edilmemiş olarak işaretli)
- Birim, özellik ve altın testler

Kapsam dışı (bilinçli olarak):

- Arayüz entegrasyonu (arayüz ekibi başka işlerde çalışıyor; Faz 4)
- Simetri, söküm erişimi, tam ağaç birleştirme, çapraz bağ (Faz 3)
- Otomatik yön seçimi (Faz 4). Faz 2'de yön kullanıcıdan gelir.
- Küpe ve kolye ucu (yüzük dışı modeller `Generic` kurallarla çalışır ama hedeflenmez)
- Mekanik yükün sayısal olarak karar vermesi (kalibrasyon gelene kadar uyarı)

### 2.2 Kilometre taşları

| # | İş | Teslim | Kabul ölçütü |
|---|---|---|---|
| M2.1 | `mesh-query`: BVH, ışın, en yakın nokta, segment mesafesi, içeride mi testi | Crate ve testler | Rastgele 10 bin sorguda kaba kuvvetle aynı sonuç; 300 bin üçgende kurulum < 0,3 s |
| M2.2 | `slicing`: katman ızgarası, sıfırdan farklı sarımla rasterleştirme, bağlı bileşen, uzaklık dönüşümü, iskelet | Crate ve testler | İlkel şekillerde alan hatası ≤ 1 piksel çevresi; iç içe kabuklar birleşim; 1000 katman < 2 s |
| M2.3 | Profil şeması ve yükleyici; başlangıç profili | `profiles/yuzuk-baslangic.json` | Geçersiz profil anlaşılır Türkçe hatayla reddedilir |
| M2.4 | Analiz: yüzük çerçevesi, yüzey sınıfları, kalınlık, adacık, yarımada; `hoylu support analyze` | CLI ve `report.json` | Üretilmiş test şekillerinde adacık sayısı doğru; gerçek yüzüklerde rapor operatörle gözden geçirilir |
| M2.5 | Talep, aday, puan ve seçim | `report.json` içinde kararlar | Her talep örtülü ya da gerekçesiyle "desteklenemedi"; determinizm testi |
| M2.6 | Ağaç ve mesh üretimi, çarpışma | `supports.stl`, `supported.stl` | Hiçbir gövde modele güvenlik mesafesinden yakın değil; tüm kabuklar kapalı |
| M2.7 | Son doğrulama ve tabla dizimiyle uçtan uca | `hoylu support model.stl --profile … --out …` ve ardından `hoylu arrange` | Son doğrulamada adacık yok; destekli yüzükler tek tablaya diziliyor |
| M2.8 | İlk fiziksel deneme turu | Baskı raporu | §4.2 |

Sıra M2.1 → M2.2 → M2.3 → M2.4 → M2.5 → M2.6 → M2.7 → M2.8. M2.1 ile M2.2 birbirinden bağımsız, paralel yürüyebilir.

**Durum (2026-12-18):**

- **M2.1 tamam:** `crates/mesh-query`.
  - BVH (binned SAH), en yakın ışın isabeti, `ray_any`, en yakın nokta, segment–mesh mesafesi, kapsül çarpışması, içeride mi testi.
  - Testler kaba kuvvet sonuçlarıyla birebir karşılaştırıyor.
  - Ölçüm (300 bin üçgenlik halka): kurulum 96 ms; 100 bin ışın 17 ms; 100 bin en yakın nokta 34 ms; 100 bin kapsül 88 ms.
- **M2.2 tamam:** `crates/slicing`.
  - Tablaya hizalı katman ızgarası, sıfırdan farklı sarımla rasterleştirme (iç içe kabuklar birleşim, ters kabuk boşluk), bağlı bileşenler (4/8 komşuluk, katman altı örtüşme sayımı), farklı X/Y piksel boyutlu tam Öklid uzaklık dönüşümü, orta eksen yaklaşımı (uzaklık sırtı).
  - Ölçüm (300 bin üçgen, 1000 katman × 1004 × 1004 piksel): dilimleme ve bileşenler toplam 11 ms; tek katman uzaklık dönüşümü 3 ms.
  - Toplam piksel sayısı kürenin analitik hacmiyle örtüşüyor.
- `mesh_core::primitives`'e küre, silindir ve torus eklendi (testler ve ileride destek geometrisi için).
- **M2.3–M2.7 ilk sürüm tamam:** `crates/support` ve `hoylu support analyze|generate`.
  - Profil şeması ve başlangıç profili (`profiles/yuzuk-baslangic.json`, kalibre edilmedi).
  - Katman analizi: adacık, yarımada, çıkıntı kenarı, katmanlar arası bağ.
  - Yüzey analizi: yerel minimum, eğim, iç içe kabukları tek katı sayan kalınlık, yüzük ekseni ve iç/dış/yan/baş sınıfları; açık uçlu yüzükler de tanınıyor.
  - Talep, aday ve kapsama: zaman damgalı birleşim–bul; adacık ve yarımada yalnızca kendi katmanındaki uçla karşılanıyor.
  - Açgözlü seçim, ters eleme ve takas.
  - Uç, boyun, baş, gövde, taban ve pahlı raft; düz, eğik ya da kırık gövde; eğik baş; çarpışma kontrolü.
  - Model ve destekler birlikte dilimlenerek son doğrulama.
  - Gerçek bir dokulu yüzükte (297 bin üçgen) toplam süre yaklaşık 1 s. 30 destek üretildi, 5 ihtiyaç karşılanamadı ve raporlandı (çok ince kenarlar, sıkışık doku).
- Faz 3'e not: gövdenin inemediği yerler için modele dayanan destek (`allow_model_anchor`) henüz yok; bu durumlar "karşılanamadı" diye raporlanıyor.

### 2.3 CLI taslağı

```text
hoylu support analyze yuzuk.stl --profile profiles/yuzuk-baslangic.json --report rapor.json
hoylu support yuzuk.stl --profile profiles/yuzuk-baslangic.json --rotate-x 0 --rotate-y 0 --out cikti/
    cikti/model.stl  cikti/supports.stl  cikti/supported.stl  cikti/report.json
hoylu arrange cikti/supported.stl:20 --out tabla/
```

## 3. Faz 3 ve Faz 4

### 3.1 Faz 3: Kuyumculuk optimizasyonu

1. Yansıma simetrisi tespiti (PCA adayları, yansıma hatası ölçümü, yerel iyileştirme) ve simetrik aday çiftleri.
2. Tam koni birleştirmeli ağaç; dal uzunluğu ve birleşme sayısı sınırları; grup halinde koparma.
3. Söküm erişimi (pense konisi), söküm yönü.
4. Gelişmiş yüzey koruma: eğrilik, koni ışınlı SDF, taş yuvası ve tırnak sezgileri, gravür alanları.
5. Kalın ana gövde ve yolluk bölgesi seçenekleri (operatör cevaplarına göre).
6. Çapraz bağlar (uzun ve ince gövdeler).
7. Mekanik yük kuralının kalibre edilmiş değerlerle karar vermesi.
8. Tesviye süresi tahmini (temas sayısı × yüzey sınıfı katsayısı, veri setinden).

### 3.2 Faz 4: Entegrasyon ve fiziksel doğrulama

1. Arayüz: Görüntüle ve onar ekranında "Destekle" adımı. Desteklerin ayrı renkte önizlemesi, yasak ve zorunlu bölge boyama, destek ekleme, silme ve taşıma, kalınlık ve yoğunluk ayarı. Arayüz ekibiyle ortak tasarlanır.
2. Yön optimizasyonu: aday yönler (dik, 30–45° ve profil önerileri) arasında puanlı arama. Ölçütler: adacık sayısı, yasak yüzeye temas, en büyük kesit alanı, yükseklik, ayak izi.
3. Tabla akışı: destekli parçaların dizimi, tabla başına parça sayısının raporlanması.
4. Veri setinin tamamıyla karşılaştırma ve profil kalibrasyonu.
5. Performans optimizasyonu (profil çıkarma, gerekirse GPU'suz SIMD).

## 4. Fiziksel doğrulama planı

### 4.1 Kalibrasyon kuponları (Faz 2 sonu ve Faz 3)

Kalibre edilmemiş parametreleri ölçmek için küçük test parçaları kullanılacak:

| Kupon | Ölçtüğü | Değişkenler |
|---|---|---|
| Asılı plakalar (farklı alan) | Tek bir uç tipinin taşıyabildiği alan | Uç çapı, alan |
| Eğimli çıkıntılar (15°–60°) | Kritik açı ve kendi kendini taşıma mesafesi | Açı, katman kalınlığı |
| Uzun gövdeler | Çap, uzunluk ve eğim sınırları (Clever Support'taki deneyin reçine sürümü) | Çap, uzunluk, eğim |
| Kopma boynu | Kopma noktasının konumu ve yüzeyde kalan iz | Boyun çapı, uzunluğu, uç gömülmesi |

### 4.2 Yüzük test turu (M2.8)

- **Örneklem:** her yüzük tipinden (düz alyans, tek taş, mıhlama) en az 2 model. Her biri hem operatörün elle desteklediği hem Hoylu'nun desteklediği hâliyle basılır.
- **Ölçümler:**
  - baskı başarılı mı,
  - eksik ya da kopuk bölge var mı,
  - söküm süresi,
  - yüzeyde kalan iz (operatör değerlendirmesi, 1–5),
  - tesviye süresi,
  - döküm sonrası durum (dökülebilir reçinedeyse).
- **Faz 3'e geçiş ölçütü:** otomatik desteklenen yüzüklerin tamamı eksiksiz basılmalı. Söküm ve tesviye süresinin elle desteklemeye göre ne kadar farklı olduğu kaydedilir; hedef değeri bu turdan sonra birlikte belirleriz.

## 5. Veri seti ve metrikler

Yapı (kullanıcının önerdiği):

```text
dataset/
  ring_001/
    raw.stl
    supported.stl
    supports.stl
    metadata.json
```

`metadata.json` önerisi:

```json
{
  "type": "ring",
  "subtype": "solitaire",
  "printer": "…", "pixel_um": [25, 25], "layer_um": 25,
  "resin": "…", "castable": true,
  "orientation_deg": [0, 45, 0],
  "operator": "…",
  "print_ok": true,
  "removal_minutes": 4.5,
  "finishing_minutes": 12,
  "surface_damage_1_5": 2,
  "notes": "İç yüzeye destek konmadı"
}
```

Veri seti büyük olacağı ve müşteri modelleri içerebileceği için **açık depoya konmaz**. `testdata`'daki kullanıcı dosyaları gibi depo dışında tutulur ve karşılaştırma aracına yol olarak verilir.

Karşılaştırma aracı (`hoylu support compare`) her model için şunları hesaplar:

| Metrik | Hesap |
|---|---|
| Destek sayısı | Destek kabuklarının modele temas eden bağlı bölgeleri |
| Destek hacmi; destek/model hacim oranı | Kapalı kabukların işaretli hacmi |
| Toplam temas alanı | Temas bölgelerindeki kesit alanı |
| Desteksiz adacık sayısı | Model ∪ destek için son doğrulama |
| Simetri sapması | Yansıtılmış temas noktalarının en yakın komşu mesafesi |
| Tahmini sökülebilirlik | Faz 3 erişim puanı |
| Tabla ayak izi | Raster izdüşüm alanı |
| Çalışma süresi | Aşama süreleri |
| Gerçek baskı başarısı, söküm süresi, yüzey hasarı, tesviye süresi | `metadata.json`'dan |

## 6. Onaydan önce gereken kararlar ve bilgiler

Bu cevaplar Faz 2'nin profilini ve öncelik sırasını belirler:

1. **Yazıcı ve reçine:** hangi yazıcılar (piksel boyutu, katman kalınlığı) ve hangi reçineler (dökülebilir mi)? İlk profil bunlara göre hazırlanır.
2. **NovaFab:** NovaFab hazır desteklenmiş bir STL'yi kendi desteğini eklemeden ve konumunu koruyarak dilimleyebiliyor mu?
3. **Yüzük kuralları** (araştırma §5.3):
   - Destek iç yüzeye mi, dış alt kısma mı konuyor?
   - Yüzük dik mi, açılı mı basılıyor?
   - Raft kullanılıyor mu?
   - Kalın ana destek yolluk görevi görüyor mu?
4. **Söküm:** kesici pense mi, koparma mı? Kürlemeden önce mi sonra mı? Yüzeyde küçük bir çıkıntı kalması mı, yüzeyden temiz kopma mı isteniyor?
5. **Örnek veri:** Faz 2 testleri için en az 5–10 yüzük, hem desteksiz (`raw.stl`) hem operatörün desteklediği hâliyle.
6. **Lisans yönü:** destek motoru da projenin geri kalanı gibi GPL-3.0-or-later olarak açık kaynak mı kalacak? Kapalı bir ticari sürüm planı varsa dış bağımlılık ve kaynak seçimleri buna göre daha da sıkılaştırılır.

## 7. İlk implementasyonun kapsamı (onay verilirse)

Onaydan sonra ilk iş M2.1 (`mesh-query`) ile M2.2 (`slicing`). Bu iki crate kuyumculuk kurallarından bağımsız. Yukarıdaki sorular cevaplanırken başlanabilir; mevcut kodun hiçbir dosyasına dokunmaz. Kuyumculuk kararlarını içeren M2.4 ve sonrası, §6'daki cevaplar geldikten sonra başlar.
