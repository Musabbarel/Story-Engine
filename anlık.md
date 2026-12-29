# Anlık durum

Son güncelleme: 2026-12-30 01:35. `/clear` sonrası önce bu dosyanın tamamını oku, sonra "İlk yapılacaklar"dan devam et.

- Aktif modlar: gece modu + geniş mod. Kullanıcı 30 Aralık 00:23'te "biraz daha gece modundan devam et, ben geleceğim, o zaman testi yaparız" dedi. Dönünce: `cargo run --release -p angine-game` ekranında açılacak ve mod sorulacak. Kendiliğinden pencere açma.
- Tam yedek (yarım işler dahil): GitHub dalı `yedek/2026-12-29-gece`.
- Proje alt-ajan limiti (`X`): 10 (dolu). Aynı anda en fazla 5 çalışır.

## İlk yapılacaklar (/clear sonrası)

Overseer 30 Aralık 01:40 civarı kendini temizledi (context 608k idi). Kullanıcı gece modunun sürmesini istedi; dönünce test dünyası ekranında açılacak.

1. `python3 .tools/overseer/context.py` çalıştır. Kendi context'in 380k ayarıyla mı başladı, bak; ilk gerçek compact'ta `~/.agents/context-guard/` sayacını kontrol et.
2. Çalışanlar: Opus-1 (F2d-2: saydam cam, paket ışığı, parçacık ışığı) ve Sonnet-2 (F10: `bench --baseline`, `errors.md`, `costs.md`, `angine new`). Bitince bildirim gelir, yoklama.
3. **Test dünyası hataları (Astra-2 buldu, düzeltilmedi).** Kullanıcı oynamadan önce düzelt. Yeni iş olarak Sonnet-2'ye (boşalınca) veya Astra-1'e ver, `freshContext: true`. Testler: `game/tests/play_stress.rs` (8 `#[ignore]`), `engine/tests/render_stress.rs`; ikisi de commit edilmedi, düzeltmeyle birlikte edilecek.
   - Kritik: oyuncu (3,17) yönünden koşup zıplayınca 1,1 m avlu duvarını aşıp boşluğa düşüyor (`pack/examples/test_assets.rs:160`): sınır çarpışmasını yükselt.
   - Yüksek: sınırda bırakılan eşya dünyadan düşüyor (`game/src/systems.rs:265`).
   - Yüksek: savurup bırakılan kılıç sonradan duvar kırıyor (`systems.rs:191`).
   - Yüksek: duvara dayalı bırakılan kılıç duvarın öbür yüzünden çıkıyor (`systems.rs:265`).
   - Orta: şarjör değiştirirken bırakılan tabanca hem elde hem havada (`game/src/lib.rs:216`).
   - Orta: ekransız oynatıcı duraklatılınca girdiyi tüketmiyor (`game/src/main.rs:453`).
   - Oynanış: sandıkla kapı zorlanabiliyor; konuşmadan uzaklaşınca seçenekler kalıyor.
4. 05:47 için alarm kur (`CronCreate`, tek sefer): Gemini kotası açılır. Önce Carbon-1 (F7), o bitince Carbon-2 (F2b hız); teker teker, `freshContext: true`. İlk koşuda `context-guard` kancasının Gemini'de çalıştığını doğrula.
5. Ajanlar durunca boş makinede ölç: `test-dunyasi` kare %1, `bodies_bench`, gece sokağı.

## Ajan havuzu

Thread kimliği = `thread:delegated-task:command%3Amcp%3A31dc8eb9-b78a-40f4-9ed5-bbd3957e14ef%3Adelegate-task%3A` + aşağıdaki son ek. Her iş, yarım iş dahil, `t3_thread_send(threadId, freshContext: true)` ile başlar; yarım işte dosyaları, kalan hatayı ve bilinenleri kısa devir notu olarak yaz. `mode: "auto"` yalnızca birkaç dakikalık küçük düzeltme içindir: eski sohbet her adımda yeniden okunur (Carbon-1: temizken 2,1M, sürdürülünce 6,9M girdi token'ı).

| Ad | Model | Son ek | Durum |
|---|---|---|---|
| Opus-1 | Opus 5.6 medium | `82e85dcc-887a-4e60-8597-56d7bc858363` | ÇALIŞIYOR (01:31, temiz bağlamla): F2d-2 saydam yüzey, `load_level` ışık bölümü, parçacık ışığı. Önceki koşu 879k context\'te durduruldu; işi `target/f2d-src` commit 927ac8d\'de |
| Opus-2 | Opus 5.6 medium | `7b06608f-8077-456a-beeb-2529fc2236c6` | Boşta. F5b kabul edildi, commit edildi |
| Sonnet-2 | Sonnet 5.6 medium | `12fee3ea-f2c1-4c33-b552-205648423162` | ÇALIŞIYOR (00:25): F10 parçaları (`errors.md`/`costs.md` üretimi, `bench` gerileme kapısı, `angine new`). `test-dunyasi` teslim edildi, overseer test ediyor |
| Astra-2 | codex gpt-6.3-astra medium | `894884bf-d31c-476f-9722-8d55350358b8` | Boşta. Test dünyası bağımsız testini teslim etti: 1 kritik, 3 yüksek, 2 orta hata (`game/tests/play_stress.rs`, 8 `#[ignore]`; `engine/tests/render_stress.rs`). Düzeltme Sonnet\'e verilecek |
| Astra-1 | codex gpt-6.3-astra medium | `301edf22-9bed-496d-aaa0-9b6943a6a1f5` | Boşta. F7 3B varlıkları commit edildi |
| Neon-1 | antigravity gemini-4-neon medium | `307594b8-f043-4538-b577-12e90285769e` | Boşta. Bağımsız F6 testini teslim etti (2 küçük hata, overseer düzeltti) |
| Carbon-1 | antigravity gemini-4-carbon medium | `7ee6eb53-c913-449e-bedf-40f8791fa0e4` | DURDU, Gemini kotası (yaklaşık 05:45): F7 yarım. 12 testten 3 geçti, 7 kaldı, 2 uzun test atlandı (`cargo test -p angine-engine --lib vehicle`). Dosyalar canlıda; temiz bağlamla sürdür |
| Carbon-2 | antigravity gemini-4-carbon medium | `0b73d8b9-1504-40a8-9dd3-3067330f6a27` | DURDU, Gemini kotası (yaklaşık 05:45): F2b hız işi, canlıda değişiklik yok; temiz bağlamla yeniden başlat |
| Haiku | yerel ajan | `a424fb4504b99ffac` | Boşta, yalnızca araştırma |
| Sonnet-1 | yerel ajan | `a137c10f409719c56` | Bağlamı dolu, iş verme |

Yerel ajanlara `/clear` sonrası ulaşılamayabilir.

## Kullanıcı kuralları (bu projede verdiği)

- **KESİN: hiçbir ajan (overseer dahil) 400k context'i geçemez** (30 Aralık). 2 compact sonrası alt ajana `/clear`; overseer 2 compact sonrası kullanıcıdan `/clear` ister, gece modunda sormaz. Uygulama: sistem promptu bölüm 8, `~/.claude/settings.json`, `~/.codex/config.toml`, `~/.gemini/config/hooks.json`, `~/.agents/context_guard.py` (yedekler `~/.agents/yedek/`). Gerçek Gemini koşusunda henüz denenmedi: ilk Carbon işinde bak. Her teslimde ve her yeni görevden önce `python3 .tools/overseer/context.py`: 300k üstündeki ajana iş vermeden önce temiz bağlam, 400k'ye yaklaşanı durdur. Kural `AGENT_RULES.md` içinde de var.
- Gemini: aynı anda en fazla 2 ajan (Carbon + Neon toplam), hepsi `medium`. Kota 5 saatte yaklaşık 9-11M girdi token'ı (3 pencerenin kaydından tahmin); mümkünse teker teker çalıştır.
- Astra: kod da yazabilir, `medium`. Kota hızlı bitti; ağır işlerde teker teker çalıştır.
- 3B işleri kullanıcının ekranında pencerede göster. Kullanıcı motor yapmadı; sade Türkçe anlat, "eli5" sever.
- Kritik kodu yazan ajan kendi işini tek başına onaylamaz; başka model de dener.
- Unity, Unreal, Godot kıyaslaması en sonda (F12, F11'den sonra). O zamana kadar "onlardan hızlı" deme.
- Görülebilen testler kullanıcının ekranında pencerede yapılır, ama yalnızca sonucu değiştirmeyecekse. Süre ölçümü ve sayı testi ekransız kalır; ölçüm sürerken pencere açılmaz.
- İsim, logo, lisans metni motor bitince. "angine" geçici ad. Depo onaysız herkese açılmaz.
- Lisans kuralı: oyun satılabilir ve kapalı kalabilir; yapımcı adı + açılışta motor adı şart; motor değişikliği aynı lisansla açılır.
- Skill bu projede yazılmaz; `yapılacakskill.md` devir dosyası her fazda güncellenir (bölüm 8 ders tablosu).
- Ağır içeriği önce skill, sonra `pack` denetimi önler. Üçgen bütçesi 100.000 (ölçümle).

## Teslim döngüsü

Yardımcılar `.tools/overseer/` içinde (git dışı):

1. Yeni boş klasör aç (`mktemp -d`), `git archive HEAD | tar -x -C $T`, yalnızca teslim edilen dosyaları kopyala. Yolu `.tools/overseer/son_temiz` dosyasına yaz.
2. `export PATH=$HOME/.cargo/bin:$PATH CARGO_TARGET_DIR=$PWD/target/temiz`. Temiz kopya ASLA canlı klasörle aynı target'ı kullanmaz (sürücü çökmesi yaptı).
3. Önce kopyada `find . -type f -exec touch {} +` (kopyalar aynı target'ı paylaşır; cargo dosya tarihine bakar, eski derlemeyi güncel sanabilir). Sonra `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, ölçüm, resimlere bak.
4. Commit: `python3 .tools/overseer/temizden.py <yollar>` test edilen dosyaları index'e koyar; `.tools/overseer/yedek_sec.sh "mesaj" <plan dosyaları>` commit + push + doğrulama yapar. Paylaşılan dosyalarda (lib.rs, error.rs, AGENTS.md, Cargo.toml/lock) başkasının yarım satırını katma.
5. `yapılacaklar.md` işaretle, `python3 .tools/overseer/map.py` (şema satırları), `yapılacakskill.md` dersi, `logbook.md` kaydı.
- Ajanlara ortak kurallar: `target/AGENT_RULES.md` (yedek `.tools/overseer/AGENT_RULES.md`). Görev metninde önce onu okut.
- `rm -rf $DEGISKEN/...` güvenlik denetimine takılır; silme yerine yeni klasör aç.
- Release: `cargo build --release`; yayın: `--profile dist`. Vulkan doğrulama: `VK_ADD_LAYER_PATH=$PWD/.tools/vvl/usr/share/vulkan/explicit_layer.d LD_LIBRARY_PATH=$PWD/.tools/vvl/usr/lib`.
- Push HTTPS + `gh auth git-credential` ile; SSH `origin` çalışmıyor.

## Biten ve GitHub'da olan (son commit için `git log`)

F0; F1; F2a + F2c (render, ışık, malzeme, sis, gölge, `angine run --scene sample|stress|night`); F3a (glTF, BC, paket); F4a (ışık pişirici); F5a (BVH, sorgu, karakter); F5b (katı cisim, menteşe, uyku); F6a hikaye; F6b animasyon CPU; F6c arayüz CPU; F6d silah ve hasar; F8a Voronoi kesici; F9 ses; F9b kayıt + ayarlar.

## Commit edilmeyen teslim

- F2b parçacık commit edildi, hız işi açık (Carbon-2, dosyalara henüz dokunmadı): `engine/src/particles/`, `engine/examples/particles*`, `docs/ai/particles.md`. 6 testi temiz kopyada geçti, görseller iyi. 4096 parçacık ortalama 1,25 ms (yük 19), hedef 0,3 ms: TUTMUYOR. Şüpheli yer: `pack()` içinde parçacık başına renk/boyut anahtarı örnekleme ve sıralama. Önce boş makinede ölç, sonra Carbon-2'ye (Gemini kotası açılınca) veya Astra-1'e hızlandırt (efekt başına önceden hesaplı 32-64 basamaklı tablo). Biçim sabit: 28 bayt.



- Boş makinede ölç: oyun adımı `e660d52` ile karşılaştır (Sonnet-2 yoğun adımlarda %10 yavaşlama ihtimali yazdı).
- `test-dunyasi` commit edildi. Pencereli duman testi yapılmadı: kullanıcı dönünce birlikte (fare yakalama, odak, ses, gamepad).
- Boş makinede ölç (yük hep 20-30): `test-dunyasi` kare %1 (yük altında 25-33 ms), `bodies_bench`, gece sokağı.

## Açık sorunlar

- Gece sokağı hepsi açık (LOD ve yeni özelliklerle): 720p GPU %1 4,7-4,8 ms; 1080p 5,4-5,6 ms (sınır 5). Opus-1 F2d-2'de bakıyor.
- CPU %1 kare ve kare takılmaları yalnızca ajanlar derlerken ölçüldü. Boş makinede yeniden ölç.
- Testler uzun: fizik (F5b'de kısalacak), `engine/tests/save.rs` 17-35 s.
- Fizik: 128 uyanık cisim yük altında 0,78-1,52 ms. Boş makinede yeniden ölç (hedef 1 ms).
- `pack` humanoid kemik listesi yer tutucu (Quaternius adayı).
- F2d paket okuyucuyu taşıyabilir; F4a'nın yeni bölümleriyle birleşmeyi kontrol et.

## Sıradaki işler

0. Test dünyasında F5b test sahnelerini de (10 kutuluk kule, 128 cisimlik yığın, menteşeli kapı, iten karakter) pencerede göster.
1. **Test dünyası, ilk oynanabilir sürüm:** F5b + F2d bitince. `game/` içinde ana döngü (girdi, 60 Hz adım, fizik, hikaye, ses, çizim, arayüz) + düz alan: yürüme, basamak, rampa, kutular, kapı, atış hedefi, FPS paneli, tuş listesi, sıfırlama. Bitince kullanıcının ekranında aç.
2. Neon-1 bağımsız test: F6 grubu bitti. Sıradaki: fizik (F5b), NPC, ışık pişirici, kırılma.
3. F7 Carbon-1'de sürüyor. F8b kalan: malzeme başına toz ve ses, paketten bağlama (F2d sonrası), bağımsız test.
4. F3b: `angine pack/check/new`, yükleyici thread, serpiştirme, displacement.
5. F10 örnek oyun, API sürüm 1, `techniques.md`, bench kapısı, Linux + Windows paketi. F11 devir.
