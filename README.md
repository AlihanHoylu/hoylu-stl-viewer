# HoyluPP

HoyluPP (Print Preparation), STL modellerini reçine baskıya hazırlamak için açık kaynaklı bir Windows uygulamasıdır. Geliştirme ortamı macOS’tur.

- STL görüntüleme (binary ve ASCII, milyonlarca üçgen); 3B, üst, ön, sağ, sol, arka ve alt görünümler, perspektif/ortografik
- Açık yüzey (delik), manifold olmayan kenar, ters yüz, ters kabuk tespiti
- AutoFix ile katı birleştirme, artık yüz temizliği, çatlak dikme, yön düzeltme ve tek tek delik kapatma
- Destekleme (geliştirme aşamasında, kuyumculuk için): adacık ve çıkıntı analizi, yüzük tanıma, desteklerin yerinin seçilmesi, modele çarpmadan tablaya inen düz veya eğik gövdeler, son katman doğrulaması
- Windows Gezgini'nde `.stl` dosya simgelerinde önizleme (GPU'suz, ~270 KB'lık eklenti)
- Tabla dizimi: parçaları adetleriyle ya da tabladaki alan paylarıyla (ör. %50 / %50), birbirine değmeden tek tablaya dizer, sığmayan adetler için uyarır; 90°, 45° veya serbest açı; tabla tek STL olarak kaydedilir
- `hoylu update` ile tek komutla güncelleme

Desteklenmiş (pre-supported) dosyalar için tasarlandı: destekler, taban ve model ayrı kabuklar olarak sayılır ve kabukların birbirine girmesi hata sayılmaz.

## Windows'a kurulum

Komut İstemi'nde (cmd) tek satır; yönetici izni gerekmez, sessiz kurar:

```bat
curl.exe -fsSL --retry 3 -o "%TEMP%\hoylu-setup.exe" https://github.com/AlihanHoylu/hoylu-stl-viewer/releases/latest/download/hoylu-setup.exe && start "" /wait "%TEMP%\hoylu-setup.exe" /S
```

Kurulumdan sonra yeni bir Komut İstemi açın. `hoylu --version` kurulu sürümü gösterir, `hoylu` uygulamayı açar. v0.1.0 kullanıyorsanız önce yukarıdaki komutu çalıştırın. Sonraki güncellemeler için:

```bat
hoylu update
```

PowerShell'de `curl` başka bir komutun takma adı olduğu için `curl.exe` yazın:

```powershell
$setup = Join-Path $env:TEMP 'hoylu-setup.exe'
curl.exe -fsSL --retry 3 -o $setup https://github.com/AlihanHoylu/hoylu-stl-viewer/releases/latest/download/hoylu-setup.exe
if ($LASTEXITCODE -eq 0) { Start-Process -FilePath $setup -ArgumentList '/S' -Wait }
```

### Windows güvenlik uyarıları

HoyluPP dosyaları henüz dijital olarak imzalı değil. Bu yüzden Windows, kurulum dosyasını tarayıcıdan indirip çalıştırdığınızda uyarı gösterebilir:

- **"Windows kişisel bilgisayarınızı korudu"** (SmartScreen): **Ek bilgi** → **Yine de çalıştır**. Yukarıdaki `curl.exe` komutuyla kurarsanız bu pencere çıkmaz.
- **Tarayıcı "yaygın olarak indirilmiyor" diyorsa**: indirmenin yanındaki **…** menüsünden **Sakla** → **Yine de sakla**.
- **Microsoft Defender dosyayı silerse**: Windows Güvenliği → Virüs ve tehdit koruması → Koruma geçmişi → ilgili kayıt → **Cihazda izin ver**. Yanlış alarmları [Microsoft'a bildirebilirsiniz](https://www.microsoft.com/en-us/wdsi/filesubmission).
- **Akıllı Uygulama Denetimi** (Windows 11) imzasız programlara izin vermez; dosyalar imzalanana kadar bu özellik açıkken HoyluPP çalışmaz.

## Kullanım

Ana menüde sağ üstteki **Ayarlar** düğmesinden **Açık**, **Koyu** veya **Sistem** temasını seçebilirsiniz. Varsayılan tema açıktır. **Sistem** seçeneği işletim sisteminin görünümünü izler. **Açılış animasyonu** aynı pencereden kapatılabilir. Tercihler her kullanıcı hesabı için ayrı kaydedilir.

HoyluPP iki çalışma ekranı sunar.

- **Model hazırlama**: tek bir modeli inceler, hataları gösterir, onarır, baskı için destekler ve kaydeder. Başka bir dosya açtığınızda açık modelin yerini alır.
- **Tabla dizimi**: birden fazla parçayı tek tablaya dizer ve tablayı STL olarak kaydeder.

Uygulamayı tek başına açtığınızda (`hoylu` ya da `hoylu-app.exe`) ana menü gelir. Buradan iki ekrandan birini ya da **Son açılanlar** listesindeki bir dosyayı seçebilirsiniz. Menüye tek dosya sürüklerseniz Model hazırlama, birden fazla dosya sürüklerseniz Tabla dizimi açılır. Bir STL dosyasını Gezgin'de **Birlikte aç → HoyluPP** ile (HoyluPP varsayılan uygulamaysa çift tıklayarak) ya da `hoylu model.stl` komutuyla açtığınızda doğrudan **Model hazırlama** ekranı gelir. Gezgin'deki **HoyluPP ile tablaya diz** komutu ise **Tabla dizimi** ekranını açar. Model hazırlama ekranındaki **Tablaya gönder** düğmesi, modeli o anki hâliyle (onarıldıysa onarılmış hâliyle) tabla dizimine ekler. Her ekranın sol üstündeki **Ana menü** düğmesi menüye döner. Açık modeller ekranlar arasında geçerken kapanmaz.

Bakış yönünü değiştirmek için sol alttaki eksen göstergesine tıklayın veya 1–7 tuşlarını kullanın. **Sığdır** tüm modeli gösterir. Modeli daha geniş alanda incelemek için **Ayarlar** yanındaki panel simgesine tıklayın. Aynı simge sol paneli geri getirir.

**Ayarlar** her ekrandan açılır. **3B görünüm** bölümünde kamera türünü ve eksen göstergesini seçebilir, görüntüleyicide baskı tablasını ve hatalı kenarları gizleyebilirsiniz. **Baskı tablası** bölümündeki ölçüler ve yerleşim tercihleri tabla dizimiyle ortaktır. **Kısayollar** bölümünde fare ve klavye kontrollerini bulabilirsiniz.

| Tuş | İşlev |
|---|---|
| 1–7 | 3B, Üst, Ön, Sağ, Sol, Arka, Alt görünüm |
| F veya çift tık | Tümünü görünüme sığdır |
| P | Perspektif / ortografik geçişi (ortografik görünümde uzaktaki parçalar küçülmez) |
| Ctrl+O | Dosya aç / parça ekle |
| Ctrl+, (macOS’ta ⌘+,) | Ayarları aç |
| Sol tık sürükle | Döndür |
| Sağ veya orta tık sürükle | Kaydır |
| Tekerlek | Yakınlaştır |

## Model kontrolü ve onarım

**Onar · AutoFix** tek STL içindeki kesişen katıları birleştirir. Ayrı STL dosyalarını Rhino’dan aynı koordinat sisteminde dışa aktardıysanız birini açıp **STL ekle ve birleştir…** ile diğerlerini seçin. Parçalar kendiliğinden hizalanmaz. Birbirine değmeyen gövdeler aynı dosyada ayrı kalır. İşlem dosyalara yazmaz. **Son işlemi geri al** bir adım geri döner. Sonucu **Kaydet…** ile ayrı bir STL olarak saklayabilirsiniz.

AutoFix açık kenar köşelerini varsayılan olarak 0,01 mm içinde birleştirir. Çift yüzleri, bağımsız tek üçgenleri ve yüzey alanı olmayan artık kabukları ayıklar. Ters yönleri düzeltir, kapalı sınırları üçgenler ve kesişen katıların birleşimini hesaplar. Başka bir katının tamamen içinde kalan katı da birleşime dahil olur. İç boşluk tasarlanmış modellerde sonucu özellikle kontrol edin. Birleşimden sonra STL hassasiyetinde kenarları, hacmi ve dış ölçüleri denetler. Kontrolü geçemeyen birleşimin yerine önceki geometriyi korur.

**Delikler** bölümünde numaraya tıklayarak açıklığa odaklanın. **Deliği kapat** (Fill Hole) yalnızca o sınırı kapatır. 400 kenarı aşan halkalar otomatik kapatma yerine bu adıma bırakılır. Uzun bir halkanın merkezinden oluşturulan yama ters katlanıyorsa işlem reddedilir. Uçları birleşmeyen açık zincirler ve sıfır alanlı üçgen uyarıları delik gibi doldurulmaz. Komut satırında `hoylu repair` aynı AutoFix işlemini uygular, `--no-fill` delik kapatmayı atlar.

Varsayılan onarım, 0,1 mm ve altındaki kısa kenarlarda dört yüzün dengeli biçimde buluştuğu temasları ayırmayı dener. Çok ince yüzleri de yeniden üçgenler. Bu işlem, tabla koordinatlarına taşınan üçgenlerin STL'ye yazılırken sıfır alana düşmesini azaltır. Komut satırında `--tolerance 0` bu yerel düzeltmeleri ve çatlak dikmeyi kapatır. Onarılan dosyayı kaydettikten sonra dilimleyicide katmanları ve destekleri kontrol edin.

## Destekleme

**Model hazırlama** ekranındaki **Destekleme** bölümü, dilimlemeyi engellemeyen uyarılarda açık kalır. Sarı üçgen uyarıları ve turuncu çoklu kenarlar destek üretimini engellemez. Tekrarlanan yüzler dengeyi bozuyorsa aynı yönlü kopyalar geçici modelden ayıklanır ve model yeniden denetlenir. Kaynak STL değişmez. Çoklu kenarlarda yön dengesizliği sürüyorsa sonuç önizleme olarak değerlendirilir ve son doğrulama başarılı sayılmaz. Açık kenarlar, ters yönlü komşu yüzler ve yazıcı çözünürlüğünde anlamlı ters kabuklar için önce onarım gerekir. Ayrıntılı tasarım `docs/support-engine-*.md` belgelerinde.

- **Baskı yönü**: model önce X, sonra Y ekseninde döndürülür (derece). 0° modeli dosyadaki hâliyle basar.
- **Otomatik yön bul ve destekle** seçili profille yaklaşık 266 yönü tarar. Mevcut X/Y değerlerini ve dosyadaki yönü de dener. Uygun adaylardan en fazla 14 tanesinde (500 bin üçgen üzerinde 10) destekleri üretir, en iyi açının çevresinde 5° aralıkla dört ek yönü kontrol eder. Arama sırasında **İptal** ile bir sonraki denemeyi durdurabilirsiniz.
- **En iyi 3 yön** altında adayları karşılaştırıp başka bir açıya geçebilirsiniz. Motor önce doğrulamadan geçmiş sonuçları, ardından daha az havada başlayan bölge ve eksik destek içerenleri tercih eder. Eşitlikte en büyük model kesitini, yüksekliği, temas yüzeylerini, söküm maliyetini, destek sayısını, hacmini ve tabla temas alanını değerlendirir. Hiçbir yön doğrulanmadıysa öneri yalnızca önizlemedir. Sınırlı arama ve katman kontrolü fiziksel baskı garantisi vermez.
- **Destekle**: model katman katman, yazıcı pikseli çözünürlüğünde dilimlenir. Desteksiz başlayan bölgeler (adacıklar) ve önceki katmandan fazla taşan çıkıntılar bulunur. Birkaç katman içinde desteklenen gövdeye kaynayan çok küçük adacıklara (ör. doku boncukları) ayrı destek konmaz. Her ihtiyacı karşılayan en az maliyetli uç seti seçilir; yüzükte iç yüz, dış yüz, yan ve baş ayrı kurallarla değerlendirilir. Gövdeler modele güvenlik mesafesinden yaklaşmadan doğrudan tablaya iner; önü kapalıysa eğilir ya da kırılarak iner.
- **Son doğrulama**: model ve destekler birlikte dilimlenir; havada başlayan bölge ya da desteklenemeyen nokta varsa uyarı çıkar.
- **Destekli kaydet…** model ve destekleri tek STL olarak yazar. **Destekli tablaya** modeli destekleriyle birlikte Tabla dizimi ekranına ekler.

Tüm ölçüler (uç çapı, gömülme, kopma boynu, gövde ve taban çapı, açılar, yükseltme, yüzey kuralları) koda değil profil dosyasına yazılır. Uygulama `profiles/yuzuk-baslangic.json` başlangıç profiliyle gelir. Bu profil **kalibre edilmemiştir**; test baskılarıyla doğrulanana kadar deneme amaçlıdır. **Profil seç…** ile başka bir profil yüklenebilir.

Komut satırından:

```sh
hoylu support analyze yuzuk.stl --profile profiles/yuzuk-baslangic.json
hoylu support generate yuzuk.stl --profile profiles/yuzuk-baslangic.json --auto-orient --out otomatik
hoylu support generate yuzuk.stl --profile profiles/yuzuk-baslangic.json --rotate-x 0 --out cikti   # model.stl, supports.stl, supported.stl, report.json
```

Otomatik aramada `report.json` içindeki `rotate_deg` seçilen açıları, `orientation.screened` ön tarama sayısını ve `orientation.ranked` tam çözünürlükte karşılaştırılan sonuçları en iyi adaydan başlayarak verir.

## Tabla dizimi

**Tabla dizimi** ekranının üstünde iki yöntem vardır:

- **Adet ile**: her parçadan istediğiniz adedi tek tablaya yerleştirir. **Diz** parçaları birbirine değmeden yerleştirir; ikinci tabla açılmaz. İstenen adetler tablaya sığmazsa sonuç kartında her parça için bir uyarı çıkar, ör. "parca.stl: 30 adetten 24 tanesi sığdı, 6 adet sığmadı". Bu durumda tabla yine dolu gösterilir: her parçadan aşağı yukarı aynı oranda (sığdığı sürece her parçadan en az bir adet) yerleştirilir, kalan boşluk adedinin en gerisinde kalan parçaya verilir. Uyarıdaki adetleri girerseniz tabla uyarısız dizilir. **Tablayı STL olarak kaydet…** tablayı tek bir dosyaya (varsayılan adı `tabla.stl`) yazar.
- **Tablayı doldur**: tek tablayı alabildiği kadar doldurur. Her parçaya, tablada kaplayacağı alanın yüzdesini (**Pay**) verirsiniz: %50 ve %50 tablayı iki parça arasında eşit böler. Paylar toplamı 100 olmak zorunda değildir; aralarındaki oran kullanılır. HoyluPP önce bu orana uyan en büyük adetleri bulur, sonra kalan boşlukları payının en gerisinde kalan ve oraya sığan parçayla doldurur. Sonuç kartı her parçanın adedini ve gerçekte kapladığı alan payını gösterir.

Tabla ölçüsü (X × Y × Z), parçalar arası boşluk, kenar payı ve döndürme iki yöntemde de ortaktır. **Döndürme** seçenekleri: yok, 90° adımlarla, 45° adımlarla ve **Serbest**. Serbest seçeneğinde HoyluPP her parçayı 5°'lik adımlarla deneyip en uygun açıyı kendisi seçer; dizim daha uzun sürer (birkaç saniye).

Bir modelden birden fazla kopya istiyorsanız modeli bir kez ekleyip **Adet** değerini − / + düğmeleriyle artırın. Saplı parçalar için **90° adımlarla** veya **45° adımlarla** seçeneği karşılıklı sıralara izin verir. HoyluPP, destekler dahil tüm üçgenlerin üstten izdüşümünü kullanır. Parçalar arasındaki boşluk yatay düzlemde ölçülür.

Algoritma, tablanın iki yönünde tek ve çift sıraları dener. Çift sıralarda bir tekrar aralığı boyunca 512 farklı kaydırmayı tarar. Dinamik programlama, hesaplanan sıra seçenekleri arasından belirli bir adedi en az yükseklikte yerleştiren kombinasyonu bulur. Bu sonuç, serbest yerleşim denemeleriyle karşılaştırılır. Her denemede tabladan taşan parçalar tablanın boşluklarına (sıra sonları, üst şerit, parça araları) izin verilen her açıyla yerleştirilmeye çalışılır. Böylece aynı tabla bölgesinde yatay ve dikey parçalar bir arada bulunabilir. Adetler sığmazsa HoyluPP önce her parçanın adedini aynı oranda azaltarak sığan en büyük adetleri bulur, sonra adedinin en gerisinde kalan parçadan başlayarak her parçaya sığdığı kadar ek adet verir ve kalan boşlukları doldurur. Arama, olası tüm açılar ve konumlar için mutlak optimumu garanti etmez.

Gezgin'den:
- STL dosyalarını seçip sağ tık → **Gönder → HoyluPP ile tablaya diz**
- Bir klasöre ya da klasörün boş yerine sağ tık → **HoyluPP ile tablaya diz** (klasördeki tüm STL'ler)

Windows 11'de bunlar sağ tık menüsünde **Daha fazla seçenek göster** altındadır.

## Yapay zekâ ile tabla hazırlama (MCP)

HoyluPP'de **Ayarlar → Bağlantılar** bölümünü açın. **Klasör seç** ile STL dosyalarınızın bulunduğu klasörü belirleyin. **Claude’a bağlan** veya **Codex’e bağlan** düğmesine basın. HoyluPP yerel sunucuyu sınar ve seçtiğiniz uygulamaya kaydeder. Claude Desktop'ı tamamen kapatıp yeniden açın veya Codex'te yeni bir oturum başlatın. Bundan sonra HoyluPP penceresini açık tutmanız gerekmez.

Klasörü değiştirirseniz ilgili uygulamanın yanındaki **Bağlantıyı güncelle** düğmesine basın. **Bağlantıyı kes** yalnızca o uygulamadaki Hoylu kaydını kaldırır. Değişikliğin uygulanması için istemciyi yeniden başlatın.

Codex'i terminalden bağlamak isterseniz `hoylu` komutunun bulunduğu bir terminalde model klasörüne geçin ve sunucuyu bir kez kaydedin.

```sh
codex mcp add hoylu -- hoylu mcp --root "$PWD"
```

Diğer yerel MCP istemcilerinde stdio komutu olarak `hoylu mcp --root "/model/klasörü"` kullanın. Sunucu yalnız seçilen klasör ve çıktı klasöründeki STL ve profil JSON dosyalarını açar. Yeni işler `HoyluPP-Ciktilar` altında ayrı klasörlere yazılır. Çıktı konumu sunucu başlatılırken `--output` ile seçilebilir. Kaynak dosyalar değişmez.

Yeni bir sohbette “Bu STL’yi Hoylu’da supportla, tablaya diz” veya “Kayıtlı tablayı kullan, bu küpeden 4 adet hazırla” diyebilirsiniz.

| Araç | İşlem |
|---|---|
| `hoylu_settings` | Kayıtlı tabla ayarlarını ve destek profilinin kalibrasyon durumunu getirir. |
| `hoylu_find_models` | Dosya adında `query` geçen STL’leri bulur. |
| `hoylu_inspect` | STL ölçülerini ve geometri hatalarını raporlar. |
| `hoylu_autofix` | STL’yi onarır ve kopyasını kaydeder. |
| `hoylu_prepare_plate` | Ham STL’leri onarır, yön seçer, destekler, dizer ve son konumlarında katmanları kontrol eder. |
| `hoylu_arrange` | Önceden desteklenmiş STL’leri doğrudan dizer ve kontrol eder. |

Örnek `hoylu_prepare_plate` parametreleri

```json
{"models":[{"path":"kupe.stl","count":2}],"plate_mm":[113.3,125,113],"gap_mm":0.2,"margin_mm":2}
```

Tabla ölçüsü verilmezse form destekleyen istemcilerde ölçü sorulur. Formu boş bırakınca, reddedince veya 20 saniye yanıt vermeyince son kaydedilen HoyluPP tabla ayarları kullanılır. İptal ederseniz işlem durur. Form desteklemeyen istemcilerde veya `ask_dimensions=false` ile kayıtlı ayarlar doğrudan kullanılır. Kayıt yoksa tabla ölçüleri profilden alınır. `profile` ile özel bir destek profili seçilebilir.

Her modelden varsayılan olarak bir adet yerleştirilir. Tablayı doldurmak için `count` vermeden `fill=true` kullanın. Model boyutu korunur. Ham modelde `width_mm` açıkça verilirse modelin ilk X genişliği bu değere eşit olacak şekilde orantılı ölçekleme yapılır.

`tabla.stl` yanında `tabla.png` ve `report.json` kaydedilir. Eksik adet veya başarısız doğrulama durumunda çıktı `preview_only` olarak işaretlenir ve `tabla-onizleme.stl` adıyla yazılır. Hiçbir parça sığmazsa araç hata döndürür. Başlangıç profili kalibre edilmemiştir. STL’yi yazıcınıza uygun dilimleyicide kontrol edip dilimlemeniz gerekir. Sunucu yazıcıya iş göndermez.

## Durum

| Faz | İçerik | Durum |
|---|---|---|
| 0 | Workspace, Docker ile Windows derlemesi, CI, kurulum paketi | ✔ |
| 1 | Görüntüleyici (wgpu) | ✔ |
| 2 | Gezgin simge önizlemesi | ✔ (Windows'ta denenecek) |
| 3 | Açık yüzey analizi | ✔ |
| 4 | Onarım | ✔ |
| 5 | Otomatik tabla dizimi | ✔ |
| 6 | Kuyumculuk destek motoru, ilk sürüm (yüzük) | ✔ (kalibrasyon ve test baskıları bekleniyor) |

## Geliştirme (macOS)

Gereken: Rust (stable) ve Docker.

```sh
cargo test --workspace                       # çekirdek testleri
cargo run -p app --release -- model.stl      # uygulamayı Mac'te çalıştır
cargo run -p cli --release -- analyze model.stl
cargo run -p cli --release -- repair model.stl onarilmis.stl
cargo run -p cli --release -- arrange parca.stl:6 diger.stl:3 --plate 218x123 --gap 2 --out cikti   # cikti/tabla.stl; sığmayan adet varsa uyarır
cargo run -p cli --release -- arrange a.stl:50 b.stl:50 --fill --rotations 72 --out cikti   # tek tablayı %50/%50 doldur, serbest açı
cargo run -p cli --release -- thumb model.stl simge.png   # Gezgin simgesiyle aynı çizim
```

Uygulama ve çekirdek Mac'te doğal olarak çalışır. Docker yalnızca Windows dosyalarını üretmek için kullanılır.

## Windows derlemesi

```sh
scripts/build-win.sh
```

İlk çalıştırmada `hoylu-winbuild` Docker imajını hazırlar (Rust, `cargo-xwin`, MSVC CRT ve Windows SDK, NSIS). Çıktılar `dist/` klasörüne yazılır:

| Dosya | Açıklama |
|---|---|
| `hoylu-app.exe` | Masaüstü uygulaması |
| `hoylu.exe` | Komut satırı aracı (`hoylu`, `hoylu update`, `hoylu arrange` …) |
| `hoylu_thumbnailer.dll` | Gezgin simge eklentisi |
| `hoylu-setup-<sürüm>.exe` | Kurulum paketi. Yönetici izni istemez, kullanıcı için kurar. |

C çalışma zamanı statik bağlanır, bu yüzden Visual C++ paketi gerekmez.

## Windows'ta test (ofis bilgisayarı)

1. Windows PC'de, yönetici PowerShell ile OpenSSH sunucusunu açın:
   ```powershell
   Add-WindowsCapability -Online -Name OpenSSH.Server~~~~0.0.1.0
   Start-Service sshd
   Set-Service -Name sshd -StartupType Automatic
   ```
   Mac ile PC aynı ağda değilse iki tarafa da [Tailscale](https://tailscale.com) kurun.
2. Mac'ten derleyip gönderin, eklentiyi kaydedin ve test edin:
   ```sh
   WIN_HOST=kullanici@ofis-pc scripts/deploy-win.sh testdata/destekli.stl
   ```
   Betik eklentiyi SSH kullanıcısı için kaydeder, dosyayı analiz eder ve simgeyi kayıtlı eklenti üzerinden (COM) çizdirir. Çıkan PNG'ler `dist/remote-thumbs/` klasörüne kopyalanır.
3. Arayüzü görmek için Mac'ten Uzak Masaüstü ("Windows App") ile bağlanın. Gezgin eski simgeleri önbellekten gösterirse, masaüstü oturumunda `scripts/win/clear-thumbcache.ps1` çalıştırın.

Simgeler Gezgini'nin Orta, Büyük ve Çok büyük simge görünümlerinde görünür. Ayrıntılar görünümünde dosya türü simgesi kalır.

## Yapı

```
crates/
  mesh-core/    STL okuma/yazma, köşe birleştirme, kenar topolojisi ve analiz
  mesh-repair/  onarım (temizlik, çatlak dikme, yön, delik kapatma)
  nesting/      tabla dizimi (izdüşüm ızgarası, en alt-sol yerleşim, tek tabla, sığmayan adetler)
  raster/       CPU rasterizer (simge ve PNG önizleme)
  thumbnailer/  Windows COM simge eklentisi (IThumbnailProvider + IInitializeWithStream)
  app/          eframe (egui + wgpu) masaüstü uygulaması
  cli/          `hoylu` komutu: analyze, repair, arrange, update, thumb, shell-thumb (Windows)
docker/         Windows çapraz derleme imajı
installer/      NSIS kurulum betiği
scripts/        derleme, Windows'a gönderme ve Windows yardımcı betikleri
testdata/       küçük örnek STL'ler ve onları üreten betik
```

`mesh-core` ve `raster` hiçbir arayüz veya Windows bağımlılığı taşımaz. Uygulama, CLI ve simge eklentisi aynı kodu kullanır.

## Lisans

[GPL-3.0-or-later](LICENSE). Bağımlılıkların lisans uyumu `cargo deny check licenses` ile denetlenir (bkz. `deny.toml`).
