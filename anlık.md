# Anlık durum

Son güncelleme: 2026-12-30 17:48. **Mola bitti**, kullanıcı döndü ve F13'ü istedi (keskin görüntü + ayna yansıması, ajan seçer). Çalışanlar: Göl sahnesi gösterildi, kullanıcı beğendi; Windows + GitHub Actions (Sonnet-2). Opus-1'in F13 render teslimi yayında (0c46fc6). Motor onarımları yayında. API dondurma yayında. Opus-1: fps::View, Stage, Game; Astra-1: başlangıç bölümü. İkisi bitince (Sonnet-2) `story-engine new game`. G7 cam ve model kusurları bitti. Opus-1 bitince: göl sahnesini yansımayla ve native çiz, boş makinede ölç (önceki ölçümde kare p99 18,99 ms, yük 7,47: sınırın üstünde, yeniden ölçülecek), pencerede kullanıcıya göster; sonra Opus-2 motor onarımları.

- Ad değişti: komut, crate'ler ve belgeler artık `story-engine` / Story Engine. Yerel klasör `ai-angine` ve T3 projesi aynı kaldı. Kayıt ve oyun kaydı (rec) biçiminin adı da değişti: kullanıcının üç kaydı yeni klasöre kopyalandı ve açıldığı denendi (`~/.local/share/story-engine-test-world`), eskiler yerinde. Eski `.rec` dosyaları yeni oyunda açılmaz; eski derleme `target/oynanis/yeni/test-dunyasi` açar.
- Depo herkese açık: `Musabbarel/Story-Engine`. Her push görünür, kişisel bilgi yazma. README'ye oyun resmi koyma; amaç optimizasyon ve ajan kullanımı. İkon: kamp ateşi (`assets/icon.svg`, geçici). Lisans kullanıcının kendi metni + CC0 cümlesi (`licenses/CC0-1.0.txt`).
- Depoda en sonda yalnızca motor + ajan .md dosyaları kalacak; asset ve zip web sitesinde (`yapılacaklar.md` F10b, taşıma yapılmadı).
- `/clear` sonrası önce bu dosyanın tamamını oku.

- Aktif modlar: gece modu + geniş mod. **Kullanıcı kararı (30 Aralık 01:52): aynı anda en fazla 3 alt ajan** ve token verimliliği en üstte; sabah kalktığında proje kota yüzünden durmuş olmasın. Kendiliğinden pencere açma, sabah düzeltilmiş oyunu göster.
- Tam yedek (yarım işler dahil): GitHub dalı `yedek/2026-12-29-gece`.
- Proje alt-ajan limiti (`X`): 10 (dolu). Aynı anda en fazla 3 çalışır (kullanıcı kararı).

## Dönünce

1. Kullanıcının cevaplamadığı sorular: patlama ışığı fazla mı; el freni zayıf mı (25'ten 10 m/s'ye 5 s); gece modu sürsün mü.
2. Yarım işler (iki ajan da mola için durduruldu, temiz bağlam + devir notu ile sürdür):
   - Sonnet-2, G7: asılı cam, `muzzle` soketinden namlu ateşi, malzeme başına toz ve ses. Canlı klasörde commit edilmemiş: `engine/src/fracture/{mod,tests}.rs`, `pack/src/fracture/mod.rs`, `game/data/tables/materials.ron`, `game/data/effects/dust_concrete.ron`, `game/src/{content,sound,systems}.rs`, `game/tests/world.rs`. Eski adlarla yedek: `target/ajan/yarim/`. Cam hatasının nedeni: destek kuralı yalnızca bağlantıya bakıyor, büyük plaka tek ince kırığın üstünde duruyor (kayıt karesi 4600-5600).
   - Opus-2, motor onarımları A1, A2, A3, A5, A6, A8, A12, A17, A18, A20, D: `target/ajan/` içindeki kendi kopyasında, ESKİ ADLARLA. Önce `python3 .tools/overseer/ad_degistir.py KOPYA` çalıştır. Liste: `target/ajan/api-inceleme.md`.
3. Sonra sırayla: B1-B8, `fps::View`, `fps::Stage` + A7/A10/A13-A16, `fps::Game<R: Rules>` ve `game/`'in ona taşınması, `story-engine new game` (inceleme bölüm F). F10b zip ve depoyu ayırma.
4. Boş makinede ölç (ajan ve oyun penceresi kapalıyken): `test-dunyasi` kare %1, `bodies_bench`, gece sokağı.
5. Oyunu pencerede açmak: `systemd-run --user --unit=angine-oyun` (oturumla ölmez). Kullanıcı "durdur" düğmesine basınca bütün alt ajanlar ve arka plan komutları kesilir.
6. `claudes-corner/` overseer'ın kendi köşesi: git dışında (`.git/info/exclude`), ASLA yükleme, ajanlara verme.

## Kota planı (gece)

- `python3 .tools/overseer/kota.py`: Claude 5 saatlik pencere tahmini. Pencere yaklaşık 127 birimde dolar. Hız en çok 25 birim/saat olmalı; 09:28'de 15 birim/saat, 25,6 birim kullanılmış.
- Kural: aynı anda en fazla 2 Claude ajanı (Opus + Sonnet). Üçüncü yer Astra içindir. Her teslimde ve yeni görevden önce `kota.py`: pencere kullanımı 100'ü geçtiyse sıfırlanmaya kadar yeni Claude işi başlatma.
- Zamanlayıcı görevi silindi (30 Aralık, mola). Gece modu yeniden iş başlatırsa yenisini kur.
- Overseer kısa çalışır: bildirim gelmeden yoklama yok, çıktı kısa, raporlar kısa istenir.

## Ajan havuzu

Thread kimliği = `thread:delegated-task:command%3Amcp%3A31dc8eb9-b78a-40f4-9ed5-bbd3957e14ef%3Adelegate-task%3A` + aşağıdaki son ek. Her iş, yarım iş dahil, `t3_thread_send(threadId, freshContext: true)` ile başlar; yarım işte dosyaları, kalan hatayı ve bilinenleri kısa devir notu olarak yaz. `mode: "auto"` yalnızca birkaç dakikalık küçük düzeltme içindir: eski sohbet her adımda yeniden okunur (Carbon-1: temizken 2,1M, sürdürülünce 6,9M girdi token'ı).

| Ad | Model | Son ek | Durum |
|---|---|---|---|
| Opus-1 | Opus 5.6 medium | `82e85dcc-887a-4e60-8597-56d7bc858363` | ÇALIŞIYOR (21:15): `fps::View`, `Stage`, `Game` ve `game/` taşıması, kopya `target/ajan/kit`. API dondurma yayında (954151a) |
| Opus-2 | Opus 5.6 medium | `7b06608f-8077-456a-beeb-2529fc2236c6` | Boşta. Motor onarımları yayında |
| Sonnet-2 | Sonnet 5.6 medium | `12fee3ea-f2c1-4c33-b552-205648423162` | Boşta. Windows işi canlıda, commit edilmedi; dal `ci/windows`, GitHub koşusu 52808528559. Kod düzeltmeleri main'de (df28062), yalnızca `.github/` canlıda commit edilmemiş. Hata çıkarsa logu ona ver (kopya `target/ajan/windows`); geçerse liste `target/ajan/windows.list` main'e (Linux doğrulamasından sonra) |
| Astra-2 | codex gpt-6.3-astra medium | `894884bf-d31c-476f-9722-8d55350358b8` | Boşta. Eşya modelleri commit edildi |
| Astra-1 | codex gpt-6.3-astra medium | `301edf22-9bed-496d-aaa0-9b6943a6a1f5` | ÇALIŞIYOR (21:25): `new game` için başlangıç bölümü modelleri, kopya `target/ajan/starter` |
| Neon-1 | antigravity gemini-4-neon medium | `307594b8-f043-4538-b577-12e90285769e` | Boşta. Gemini 4 Ocak 23:00 civarına kadar kapalı |
| Carbon-1 | antigravity gemini-4-carbon medium | `7ee6eb53-c913-449e-bedf-40f8791fa0e4` | Boşta. Gemini 4 Ocak 23:00 civarına kadar kapalı |
| Carbon-2 | antigravity gemini-4-carbon medium | `0b73d8b9-1504-40a8-9dd3-3067330f6a27` | DURDU: Gemini HAFTALIK kotası doldu, 4 Ocak 23:00 civarı açılır. İşi Opus-1 aldı |
| Haiku | yerel ajan | `a424fb4504b99ffac` | Boşta, yalnızca araştırma |
| Sonnet-1 | yerel ajan | `a137c10f409719c56` | Bağlamı dolu, iş verme |

Yerel ajanlara `/clear` sonrası ulaşılamayabilir.

## Kullanıcı kuralları (bu projede verdiği)

- **KESİN: hiçbir ajan (overseer dahil) 400k context'i geçemez** (30 Aralık). 2 compact sonrası alt ajana `/clear`; overseer 2 compact sonrası kullanıcıdan `/clear` ister, gece modunda sormaz. Uygulama: sistem promptu bölüm 8, `~/.claude/settings.json`, `~/.codex/config.toml`, `~/.gemini/config/hooks.json`, `~/.agents/context_guard.py` (yedekler `~/.agents/yedek/`). Her teslimde ve her yeni görevden önce `python3 .tools/overseer/context.py`: 300k üstündeki ajana iş vermeden önce temiz bağlam, 400k'ye yaklaşanı durdur. Kural `AGENT_RULES.md` içinde de var.
- **Gemini 4 Ocak 2027 23:00 civarına kadar yok** (haftalık kota). O zamana kadar Neon/Carbon işleri Astra veya Opus'a gider.
- Gemini: aynı anda en fazla 2 ajan (Carbon + Neon toplam), hepsi `medium`. Kota 5 saatte yaklaşık 9-11M girdi token'ı (3 pencerenin kaydından tahmin); mümkünse teker teker çalıştır.
- Astra: kod da yazabilir, `medium`. Kota hızlı bitti; ağır işlerde teker teker çalıştır.
- 3B işleri kullanıcının ekranında pencerede göster. Kullanıcı motor yapmadı; sade Türkçe anlat, "eli5" sever.
- Kritik kodu yazan ajan kendi işini tek başına onaylamaz; başka model de dener.
- Unity, Unreal, Godot kıyaslaması en sonda (F12, F11'den sonra). O zamana kadar "onlardan hızlı" deme.
- Görülebilen testler kullanıcının ekranında pencerede yapılır, ama yalnızca sonucu değiştirmeyecekse. Süre ölçümü ve sayı testi ekransız kalır; ölçüm sürerken pencere açılmaz.
- Ad "Story Engine", komut ve crate `story-engine` (30 Aralık). Depo herkese açık.
- Lisans kuralı: oyun satılabilir ve kapalı kalabilir; yapımcı adı + açılışta motor adı şart; motor değişikliği aynı lisansla açılır.
- Skill bu projede yazılmaz; `yapılacakskill.md` devir dosyası her fazda güncellenir (bölüm 8 ders tablosu).
- Ağır içeriği önce skill, sonra `pack` denetimi önler. Üçgen bütçesi 100.000 (ölçümle).

## Teslim döngüsü

Yardımcılar `.tools/overseer/` içinde (git dışı; `kopyala.sh <yollar>` 1. adımı yapar, `dogrula_ayri.sh` oturumdan bağımsız doğrular (birim `angine-dogrula`), `index_sec.sh` yalnızca index'i commit eder, yolları `son_dosyalar`'a yazar):

1. Yeni boş klasör aç (`mktemp -d`), `git archive HEAD | tar -x -C $T`, yalnızca teslim edilen dosyaları kopyala. Yolu `.tools/overseer/son_temiz` dosyasına yaz.
2. `export PATH=$HOME/.cargo/bin:$PATH CARGO_TARGET_DIR=$PWD/target/temiz`. Temiz kopya ASLA canlı klasörle aynı target'ı kullanmaz (sürücü çökmesi yaptı).
3. Önce kopyada `find . -type f -exec touch {} +` (kopyalar aynı target'ı paylaşır; cargo dosya tarihine bakar, eski derlemeyi güncel sanabilir). Sonra `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, ölçüm, resimlere bak.
4. Commit: `python3 .tools/overseer/temizden.py <yollar>` test edilen dosyaları index'e koyar; `.tools/overseer/yedek_sec.sh "mesaj" <plan dosyaları>` commit + push + doğrulama yapar. Paylaşılan dosyalarda (lib.rs, error.rs, AGENTS.md, Cargo.toml/lock) başkasının yarım satırını katma.
5. `yapılacaklar.md` işaretle, `python3 .tools/overseer/map.py` (şema satırları), `yapılacakskill.md` dersi, `logbook.md` kaydı.
- Ajanlara ortak kurallar: `target/AGENT_RULES.md` (yedek `.tools/overseer/AGENT_RULES.md`). Görev metninde önce onu okut.
- `/tmp` RAM'dedir (tmpfs, 7,8 GB). Ajanların `/tmp` içindeki derlemeleri 7,2 GB doldurup makineyi takasa soktu; derlemeler çok yavaşladı (08:05'te bulundu, eskiler `target/tmp_tasinan/` içine taşındı, silinebilir). Derleme klasörleri `target/ajan/` içinde olmalı; teslimlerde `df -h /tmp` bak.
- **`target/` temizliği (kullanıcı onayladı, 30 Aralık):** biten işlerin derleme çıktısı `cargo clean --profile dev|release --target-dir <klasör>` ile silinir; kaynak kopyaları, `shots`, `oynanis`, çalışan ajanların klasörleri kalır. Liste `.tools/overseer/temizlik.txt`. Her commit edilen teslimden sonra o işin klasörünü temizle. Kalanlar: kök `debug` + `release` (Sonnet-2 canlı klasörde kullanabilir), `g5ref`, `ajan/{preview,items,tmp.gk}`; `f5`, `a1/verify`, `tmp_tasinan/f7-build` içinde `CACHEDIR.TAG` yok, cargo reddetti. Yapılacak: dev profilinde hata ayıklama bilgisini küçült (Sonnet-2 bitince).
- `rm -rf` izin ekranına takılır ve ajan sessizce bekler (Astra-2 07:04'te 45 dakika bekledi; overseer izin veremez). Silme yerine yeni klasör aç, görev metninde "hiçbir şeyi silme" yaz. Bir ajanın context boyu 20 dakika değişmezse `t3_thread_read` ile bak.
- Release: `cargo build --release`; yayın: `--profile dist`. Vulkan doğrulama: `VK_ADD_LAYER_PATH=$PWD/.tools/vvl/usr/share/vulkan/explicit_layer.d LD_LIBRARY_PATH=$PWD/.tools/vvl/usr/lib`.
- Push HTTPS + `gh auth git-credential` ile; SSH `origin` çalışmıyor.

## Biten ve GitHub'da olan (son commit için `git log`)

F0; F1; F2a + F2c (render, ışık, malzeme, sis, gölge, `story-engine run --scene sample|stress|night`); F3a (glTF, BC, paket); F4a (ışık pişirici); F5a (BVH, sorgu, karakter); F5b (katı cisim, menteşe, uyku); F6a hikaye; F6b animasyon CPU; F6c arayüz CPU; F6d silah ve hasar; F8a Voronoi kesici; F9 ses; F9b kayıt + ayarlar.

## Commit edilmeyen teslim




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
4. F3b: `story-engine pack/check/new`, yükleyici thread, serpiştirme, displacement.
5. F10 örnek oyun, API sürüm 1, `techniques.md`, bench kapısı, Linux + Windows paketi. F11 devir.
