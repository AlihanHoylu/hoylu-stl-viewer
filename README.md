# Hoylu

Reçine (MSLA) baskı için açık kaynak STL görüntüleyici ve hazırlık aracı. Windows için geliştiriliyor; geliştirme macOS'ta yapılıyor.

- STL görüntüleme (binary ve ASCII, milyonlarca üçgen)
- Açık yüzey (delik), manifold olmayan kenar, ters yüz, ters kabuk tespiti
- Onarım: çatlak dikme, yön düzeltme, delik kapatma, ters kabuk düzeltme
- Windows Gezgini'nde `.stl` dosya simgelerinde önizleme (GPU'suz, ~270 KB'lık eklenti)
- Planlanan: birden fazla parçayı tablaya otomatik dizme

Desteklenmiş (pre-supported) dosyalar için tasarlandı: destekler, taban ve model ayrı kabuklar olarak sayılır ve kabukların birbirine girmesi hata sayılmaz.

## Windows'a kurulum

Komut İstemi'nde (cmd) tek satır; yönetici izni gerekmez, sessiz kurar:

```bat
curl -L -o %TEMP%\hoylu-setup.exe https://github.com/AlihanHoylu/hoylu-stl-viewer/releases/latest/download/hoylu-setup.exe && %TEMP%\hoylu-setup.exe /S
```

PowerShell'de `curl` başka bir komutun takma adı olduğu için `curl.exe` yazın:

```powershell
curl.exe -L -o $env:TEMP\hoylu-setup.exe https://github.com/AlihanHoylu/hoylu-stl-viewer/releases/latest/download/hoylu-setup.exe; & $env:TEMP\hoylu-setup.exe /S
```

## Durum

| Faz | İçerik | Durum |
|---|---|---|
| 0 | Workspace, Docker ile Windows derlemesi, CI, kurulum paketi | ✔ |
| 1 | Görüntüleyici (wgpu) | ✔ |
| 2 | Gezgin simge önizlemesi | ✔ (Windows'ta denenecek) |
| 3 | Açık yüzey analizi | ✔ |
| 4 | Onarım | ✔ |
| 5 | Otomatik tabla dizimi | — |

## Geliştirme (macOS)

Gereken: Rust (stable) ve Docker.

```sh
cargo test --workspace                       # çekirdek testleri
cargo run -p app --release -- model.stl      # uygulamayı Mac'te çalıştır
cargo run -p cli --release -- analyze model.stl
cargo run -p cli --release -- repair model.stl onarilmis.stl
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
| `hoylu.exe` | Masaüstü uygulaması |
| `hoylu-cli.exe` | Komut satırı aracı |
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
  raster/       CPU rasterizer (simge ve PNG önizleme)
  thumbnailer/  Windows COM simge eklentisi (IThumbnailProvider + IInitializeWithStream)
  app/          eframe (egui + wgpu) masaüstü uygulaması
  cli/          analyze, repair, thumb, shell-thumb (Windows) komutları
docker/         Windows çapraz derleme imajı
installer/      NSIS kurulum betiği
scripts/        derleme, Windows'a gönderme ve Windows yardımcı betikleri
testdata/       küçük örnek STL'ler ve onları üreten betik
```

`mesh-core` ve `raster` hiçbir arayüz veya Windows bağımlılığı taşımaz. Uygulama, CLI ve simge eklentisi aynı kodu kullanır.

## Lisans

[GPL-3.0-or-later](LICENSE). Bağımlılıkların lisans uyumu `cargo deny check licenses` ile denetlenir (bkz. `deny.toml`).
