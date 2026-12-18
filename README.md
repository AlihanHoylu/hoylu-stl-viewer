# Hoylu

Reçine (MSLA) baskı için açık kaynak STL görüntüleyici ve hazırlık aracı. Windows için geliştiriliyor; geliştirme macOS'ta yapılıyor.

- STL görüntüleme (binary ve ASCII, milyonlarca üçgen); 3B, üst, ön, sağ, sol, arka ve alt görünümler, perspektif/ortografik
- Açık yüzey (delik), manifold olmayan kenar, ters yüz, ters kabuk tespiti
- Onarım: çatlak dikme, yön düzeltme, delik kapatma (8 şeklinde sınırlar dahil), ters kabuk düzeltme
- Windows Gezgini'nde `.stl` dosya simgelerinde önizleme (GPU'suz, ~270 KB'lık eklenti)
- Tabla dizimi: parçaları adetleriyle ya da tabladaki alan paylarıyla (ör. %50 / %50), birbirine değmeden dizer; 90°, 45° veya serbest açı; her tabla ayrı STL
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

Hoylu'nun dosyaları henüz dijital olarak imzalı değil. Bu yüzden Windows, kurulum dosyasını tarayıcıdan indirip çalıştırdığınızda uyarı gösterebilir:

- **"Windows kişisel bilgisayarınızı korudu"** (SmartScreen): **Ek bilgi** → **Yine de çalıştır**. Yukarıdaki `curl.exe` komutuyla kurarsanız bu pencere çıkmaz.
- **Tarayıcı "yaygın olarak indirilmiyor" diyorsa**: indirmenin yanındaki **…** menüsünden **Sakla** → **Yine de sakla**.
- **Microsoft Defender dosyayı silerse**: Windows Güvenliği → Virüs ve tehdit koruması → Koruma geçmişi → ilgili kayıt → **Cihazda izin ver**. Yanlış alarmları [Microsoft'a bildirebilirsiniz](https://www.microsoft.com/en-us/wdsi/filesubmission).
- **Akıllı Uygulama Denetimi** (Windows 11) imzasız programlara izin vermez; dosyalar imzalanana kadar bu özellik açıkken Hoylu çalışmaz.

## Kullanım

Hoylu'nun iki ayrı çalışma ekranı vardır:

- **Görüntüle ve onar**: tek bir modeli inceler, hataları gösterir, onarır ve kaydeder. Başka bir dosya açtığınızda açık modelin yerini alır.
- **Tabla dizimi**: birden fazla parçayı tablalara dizer ve her tablayı STL olarak kaydeder.

Uygulamayı tek başına açtığınızda (`hoylu` ya da `hoylu-app.exe`) ana menü gelir. Buradan iki ekrandan birini ya da **Son açılanlar** listesindeki bir dosyayı seçebilirsiniz. Menüye tek dosya sürüklerseniz Görüntüle ve onar, birden fazla dosya sürüklerseniz Tabla dizimi açılır. Bir STL dosyasını Gezgin'de **Birlikte aç → Hoylu** ile (Hoylu varsayılan uygulamaysa çift tıklayarak) ya da `hoylu model.stl` komutuyla açtığınızda doğrudan **Görüntüle ve onar** ekranı gelir. Gezgin'deki **Hoylu ile tablaya diz** komutu ise **Tabla dizimi** ekranını açar. Görüntüle ve onar ekranındaki **Tablaya gönder** düğmesi, modeli o anki hâliyle (onarıldıysa onarılmış hâliyle) tabla dizimine ekler. Her ekranın sol üstündeki **Ana menü** düğmesi menüye döner. Açık modeller ekranlar arasında geçerken kapanmaz.

3B görünümün üstündeki düğmeler kamerayı hazır açılara çevirir. Sol alttaki eksen göstergesinde bir eksene tıklamak da o yönden bakmayı sağlar.

| Tuş | İşlev |
|---|---|
| 1–7 | 3B, Üst, Ön, Sağ, Sol, Arka, Alt görünüm |
| F veya çift tık | Tümünü görünüme sığdır |
| P | Perspektif / ortografik geçişi (ortografik görünümde uzaktaki parçalar küçülmez) |
| Ctrl+O | Dosya aç / parça ekle |
| Sol tık sürükle | Döndür |
| Sağ veya orta tık sürükle | Kaydır |
| Tekerlek | Yakınlaştır |

## Model kontrolü ve onarım

Üçgen ve kabuk sayıları modelin yapısını gösterir. Açık kenar sayısı sıfır olsa bile aynı kenarı üç veya daha fazla yüz paylaşabilir. **Onar** işleminden sonra Hoylu modeli yeniden analiz eder ve çözülemeyen sorunları gösterir.

Onarım önce birbirine 0,01 mm'den yakın açık kenar köşelerini birleştirir (çatlak dikme), sonra delikleri kapatır. Delik sınırı aynı köşeden iki kez geçiyorsa (8 şekli) iki ayrı halkaya bölünüp ayrı ayrı doldurulur. Doldurma, modelde zaten var olan bir kenarı ya da üçgeni yeniden kullanmaz; böylece kapanan delik yerine yeni bir "üç yüzün paylaştığı kenar" hatası oluşmaz. Köşe birleştirme bir dikişi düğümleyip sonucu kötüleştirirse Hoylu, Magics'teki delik doldurma gibi, delikleri birleştirme yapmadan olduğu gibi kapatan sonucu seçer.

Varsayılan onarım, 0,1 mm ve altındaki kısa kenarlarda dört yüzün dengeli biçimde buluştuğu temasları ayırmayı dener. Çok ince yüzleri de yeniden üçgenler. Bu işlem, tabla koordinatlarına taşınan üçgenlerin STL'ye yazılırken sıfır alana düşmesini azaltır. Komut satırında `--tolerance 0` bu yerel düzeltmeleri ve çatlak dikmeyi kapatır. Onarılan dosyayı kaydettikten sonra dilimleyicide katmanları ve destekleri kontrol edin.

## Tabla dizimi

**Tabla dizimi** ekranının üstünde iki yöntem vardır:

- **Adet ile**: her parçadan istediğiniz adedi yerleştirir. **Diz** parçaları birbirine değmeden yerleştirir; sığmayanlar için yeni tablalar açılır ve yan yana çizilir. Yüksek parçalar aynı tablada toplanır, çünkü reçine baskıda süreyi tabladaki en yüksek parça belirler. **Tablaları STL olarak kaydet…** her tablayı ayrı bir dosyaya (`tabla-1.stl`, `tabla-2.stl` …) yazar.
- **Tablayı doldur**: tek tablayı alabildiği kadar doldurur. Her parçaya, tablada kaplayacağı alanın yüzdesini (**Pay**) verirsiniz: %50 ve %50 tablayı iki parça arasında eşit böler. Paylar toplamı 100 olmak zorunda değildir; aralarındaki oran kullanılır. Hoylu önce bu orana uyan en büyük adetleri bulur, sonra kalan boşlukları payının en gerisinde kalan ve oraya sığan parçayla doldurur. Sonuç kartı her parçanın adedini ve gerçekte kapladığı alan payını gösterir.

Tabla ölçüsü (X × Y × Z), parçalar arası boşluk, kenar payı ve döndürme iki yöntemde de ortaktır. **Döndürme** seçenekleri: yok, 90° adımlarla, 45° adımlarla ve **Serbest**. Serbest seçeneğinde Hoylu her parçayı 5°'lik adımlarla deneyip en uygun açıyı kendisi seçer; dizim daha uzun sürer (birkaç saniye).

Bir modelden birden fazla kopya istiyorsanız modeli bir kez ekleyip **Adet** değerini − / + düğmeleriyle artırın. Saplı parçalar için **90° adımlarla** veya **45° adımlarla** seçeneği karşılıklı sıralara izin verir. Hoylu, destekler dahil tüm üçgenlerin üstten izdüşümünü kullanır. Parçalar arasındaki boşluk yatay düzlemde ölçülür.

Algoritma, tablanın iki yönünde tek ve çift sıraları dener. Çift sıralarda bir tekrar aralığı boyunca 512 farklı kaydırmayı tarar. Dinamik programlama, hesaplanan sıra seçenekleri arasından belirli bir adedi en az yükseklikte yerleştiren kombinasyonu bulur. Bu sonuç, serbest yerleşim denemeleriyle karşılaştırılır. Her sonuçta, sonraki tablalara kalan parçalar önceki tablaların boşluklarına (sıra sonları, üst şerit, parça araları) izin verilen her açıyla yerleştirilmeye çalışılır. Böylece aynı tabla bölgesinde yatay ve dikey parçalar bir arada bulunabilir; boşalan tablalar kaldırılır. Bir parça yalnızca kendisinden alçak olmayan bir tablaya taşınır, böylece hiçbir tablanın baskı süresi uzamaz. Öncelik tüm parçaları yerleştirmek, ardından tabla sayısını ve toplam baskı yüksekliğini azaltmaktır. Arama, olası tüm açılar ve konumlar için mutlak optimumu garanti etmez.

Gezgin'den:
- STL dosyalarını seçip sağ tık → **Gönder → Hoylu ile tablaya diz**
- Bir klasöre ya da klasörün boş yerine sağ tık → **Hoylu ile tablaya diz** (klasördeki tüm STL'ler)

Windows 11'de bunlar sağ tık menüsünde **Daha fazla seçenek göster** altındadır.

## Durum

| Faz | İçerik | Durum |
|---|---|---|
| 0 | Workspace, Docker ile Windows derlemesi, CI, kurulum paketi | ✔ |
| 1 | Görüntüleyici (wgpu) | ✔ |
| 2 | Gezgin simge önizlemesi | ✔ (Windows'ta denenecek) |
| 3 | Açık yüzey analizi | ✔ |
| 4 | Onarım | ✔ |
| 5 | Otomatik tabla dizimi | ✔ |

## Geliştirme (macOS)

Gereken: Rust (stable) ve Docker.

```sh
cargo test --workspace                       # çekirdek testleri
cargo run -p app --release -- model.stl      # uygulamayı Mac'te çalıştır
cargo run -p cli --release -- analyze model.stl
cargo run -p cli --release -- repair model.stl onarilmis.stl
cargo run -p cli --release -- arrange parca.stl:6 diger.stl:3 --plate 218x123 --gap 2 --out tablalar
cargo run -p cli --release -- arrange a.stl:50 b.stl:50 --fill --rotations 72 --out tablalar   # tek tablayı %50/%50 doldur, serbest açı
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
  nesting/      tabla dizimi (izdüşüm ızgarası, en alt-sol yerleşim, yüksekliğe göre gruplama)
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
