# Anlık durum

Son güncelleme: 2026-12-30 09:45. **KULLANICI 09:28'DE DÖNDÜ**, gece özeti verildi, kalan işler ve "kim ne yapıyor" anlatıldı. **Depo 10:10'da kullanıcı isteğiyle HERKESE AÇILDI ve adı `Musabbarel/Story-Engine` oldu** (geçmiş tarandı, temiz); artık her push herkese görünür, plan dosyalarına kişisel bilgi yazma. Kullanıcı KARARI (10:18): tek zip dağıtımı, `yapılacaklar.md` F10b. Cevap bekleyen: LICENSE'a örnek içerik istisnası ve assetler için CC0 (metin kullanıcıya önerildi). Kullanıcı LİSANS METNİNİ KENDİSİ YAZIYOR (10:00); üçüncü taraf kütüphane listesi verildi: MPL-2.0 olan yalnızca Symphonia (OGG çözücü), kalanı izin verici; DejaVu Sans yazı tipi gömülü; kopyalanmış kod ve dış model yok. İki soru cevap bekliyor: oyun denemesi (patlama ışığı, el freni), gece modu sürsün mü. `target/` temizliği onaylandı ve yapıldı (104 GB açıldı, 179 GB boş). Oyun 09:36'da açıldı ama overseer `/clear` yapınca kapandı (süreçler oturumun systemd scope'unda ölür, `setsid` yetmez); `systemd-run --user --unit=angine-oyun` ile yeniden açıldı, kayıt `target/oynanis/kullanici-1230-*.rec`. Gece modunu o kapatana kadar sürdür; cevabını bekle. `/clear` sonrası önce bu dosyanın tamamını oku, sonra "İlk yapılacaklar"dan devam et.

- Aktif modlar: gece modu + geniş mod. **Kullanıcı kararı (30 Aralık 01:52): aynı anda en fazla 3 alt ajan** ve token verimliliği en üstte; sabah kalktığında proje kota yüzünden durmuş olmasın. Kendiliğinden pencere açma, sabah düzeltilmiş oyunu göster.
- Tam yedek (yarım işler dahil): GitHub dalı `yedek/2026-12-29-gece`.
- Proje alt-ajan limiti (`X`): 10 (dolu). Aynı anda en fazla 3 çalışır (kullanıcı kararı).

## İlk yapılacaklar (/clear sonrası)

Overseer 09:28'de kendini üçüncü kez temizledi (context 273k, token tasarrufu; compact sayısı 0). Gece modu sürüyor.

1. `kota.py` ve `context.py` çalıştır. 400k sınırı Claude'da kanıtlandı: Opus-2 05:09'da 346k'den 84k'ye indi, sayaç `~/.agents/context-guard/` içinde. Gemini kancası 06:12'de Carbon-2 koşusunda çalışırken görüldü ve context boyunu doğru okudu (94k); durdurma anı (380k) henüz yaşanmadı.
2. **Sabah (kullanıcı dönünce) sun:** düzeltilmiş oyunu pencerede aç, kısa gece özeti ver, gece modunu sor. Pencerede birlikte denenecek: tekerlek, 30 FPS, çömelme, gamepad, ses, el bombası ve variller (parlama şiddeti fazla olabilir), araba ve tekne (F1 Avlu, F2 Yol, F3 Göl; el freni fiziğe göre doğru ama zayıf: 25'ten 10 m/s'ye 5 s, güçlendirelim mi?). Eski oyun kayıtları açılmaz. Söylenecek ayrıca: Gemini haftalık kotası 4 Ocak'a kadar dolu; `/tmp` RAM olduğu için derlemeler makineyi takasa sokmuştu (07:00-08:05), düzeldi. Kalıcı kopyadan derle: `git archive HEAD` ile `target/oynanis/src` (yeni boş klasör), `cargo build --release -p angine-game`; `--record` ile başlat (`/tmp` içindeki kopya yolu ikiliye gömülür, yeniden başlatmada kaybolur). Kullanıcının istekleri: `yapılacaklar.md` "Kullanıcı geri bildirimi" (G1-G6). FPS cevabı: kaydında oyundan gelen takılma bulunmadı, düşüş ajanların derlemesindendi; boş makinede oynayıp doğrulasın.
3. (09:28) Doğrulama veya commit bekleyen overseer işi YOK. G3 + G4 (795975b), F7 motor (1d15ac1), F7 oyun (44f9226) commit. F8b düzeltmesi c77779e. F2b hız 7ecb86e. Araç kusurları 588922a (603 test). (10:06) G5 aşama 1 teslim edildi, `target/temiz_kopya.q3AH` içinde doğrulanıyor (arka plan `dogrula.sh`); geçerse `temizden.py` + `yedek_sec.sh` ile commit, sonra Astra-2'nin eşya modelleri. Çalışanlar: Sonnet-2 (G7: asılı cam, namlu ateşi, malzeme tozu/sesi), Astra-1 (F10 modelleri, 10:12'de sürdürüldü), README + LICENSE commit edildi (10:20). Opus-1 `angine preview` işini TESLİM ETTİ (10:09), doğrulama bekliyor, G5 commitinden SONRA: `cli/src/{preview,main,check}.rs`, `cli/tests/preview.rs`, `pack/src/lib.rs`, `engine/src/anim/mod.rs`, `engine/src/core/error.rs`, `docs/ai/{animation,assets,errors}.md`, AGENTS.md satırı. Bulduğu model kusurları (Astra'ya): `person` `death` ayak 0,2 m batıyor, `sword_swing` sağ bilek yassı, tekne kıç aynası V gövdeden taşıyor, araba ön kapı rengi farklı. Astra-1 (F10 modelleri) OpenAI kotasında durdu, 10:08'de açılır: sonra temiz bağlamla sürdür (tablodaki not). Teslimde: `bash .tools/overseer/kopyala.sh <yollar>`, `bash .tools/overseer/dogrula.sh '<ek komutlar>'` (arka planda, `t3_background_wait`), sonra `python3 .tools/overseer/temizden.py <yollar>` + `yedek_sec.sh`. Sırada: namlu ateşi yanlış yerde (`game/src/systems.rs:144` sabit konum kullanıyor; tabancanın `muzzle` soketi kullanılmalı; Sonnet), G5 aşama 2 `angine new game` (Sonnet), F8 malzeme başına toz ve ses, patlama parlaması kullanıcıyla ayar.
4. Gemini 4 Ocak'a kadar yok. Claude penceresi 07:33'te sıfırlandı, 12:33'e kadar sürer.
5. Ajanlar durunca ve oyun penceresi kapanınca boş makinede ölç: `test-dunyasi` kare %1, `bodies_bench`, gece sokağı.

## Kota planı (gece)

- `python3 .tools/overseer/kota.py`: Claude 5 saatlik pencere tahmini. Pencere yaklaşık 127 birimde dolar. Hız en çok 25 birim/saat olmalı; 09:28'de 15 birim/saat, 25,6 birim kullanılmış.
- Kural: aynı anda en fazla 2 Claude ajanı (Opus + Sonnet). Üçüncü yer Astra içindir. Her teslimde ve yeni görevden önce `kota.py`: pencere kullanımı 100'ü geçtiyse sıfırlanmaya kadar yeni Claude işi başlatma.
- Kota keserse: T3 zamanlayıcısı overseer'ı uyandırır (02:37 tek sefer, sonra 50 dakikada bir: `scheduled-task:863fcf12-3b93-4277-aa85-c35c908ce26c`). Gece modu kapanınca bu görevi sil.
- Overseer kısa çalışır: bildirim gelmeden yoklama yok, çıktı kısa, raporlar kısa istenir.

## Ajan havuzu

Thread kimliği = `thread:delegated-task:command%3Amcp%3A31dc8eb9-b78a-40f4-9ed5-bbd3957e14ef%3Adelegate-task%3A` + aşağıdaki son ek. Her iş, yarım iş dahil, `t3_thread_send(threadId, freshContext: true)` ile başlar; yarım işte dosyaları, kalan hatayı ve bilinenleri kısa devir notu olarak yaz. `mode: "auto"` yalnızca birkaç dakikalık küçük düzeltme içindir: eski sohbet her adımda yeniden okunur (Carbon-1: temizken 2,1M, sürdürülünce 6,9M girdi token'ı).

| Ad | Model | Son ek | Durum |
|---|---|---|---|
| Opus-1 | Opus 5.6 medium | `82e85dcc-887a-4e60-8597-56d7bc858363` | ÇALIŞIYOR (09:11, temiz bağlamla): `angine preview` komutu, `cli/src/preview.rs` |
| Opus-2 | Opus 5.6 medium | `7b06608f-8077-456a-beeb-2529fc2236c6` | Boşta. 11 araç kusuru düzeltmesi commit edildi |
| Sonnet-2 | Sonnet 5.6 medium | `12fee3ea-f2c1-4c33-b552-205648423162` | ÇALIŞIYOR (10:06, temiz bağlamla): G7 asılı cam, namlu ateşi, malzeme başına toz ve ses. Sonraki işi: G5 aşama 2 `angine new game` |
| Astra-2 | codex gpt-6.3-astra medium | `894884bf-d31c-476f-9722-8d55350358b8` | Boşta. Eşya modelleri teslim (09:24), resim iyi (`target/shots/items.png`). Dosyalar `target/ajan/items.wYzuyU/` içinde: `pack/examples/test_assets.rs`, `game/assets/{test_world.glb,hands.glb,README.md}`. G5 aşama 1 commitinden SONRA canlıya kopyala, temiz kopyada doğrula, commit |
| Astra-1 | codex gpt-6.3-astra medium | `301edf22-9bed-496d-aaa0-9b6943a6a1f5` | KOTADA DURDU (09:40), 10:08'den sonra `freshContext: true` ile sürdür. İş: F10 örnek oyunun modelleri; ilk görev metni bu thread'in 09:26 mesajında (`t3_thread_read`), tam metni yeniden gönder. Yarım iş `target/ajan/tmp.gkYOr8Qahh/` içinde: `pack/examples/story_assets.rs`, `sample/assets/` beş GLB (check 0 hata/uyarı, kontrol noktası 2.652 üçgen), geçici çekim örneği. İki çekim turu yapıldı; kar yamaları, anahtar, taş, pasaport tutuşu düzeltildi. Kalan: el animasyonlarını hareket ortasında kontrol, iki üretim aynı mı, clippy, fmt, `target/shots/story.png`, `sample/assets/README.md`, canlıya kopya, logbook |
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
- Genel ad "Story Engine" (30 Aralık); komut ve crate adları hâlâ `angine`, F10'da toplu değişir. Logo motor bitince. Depo herkese açık.
- Lisans kuralı: oyun satılabilir ve kapalı kalabilir; yapımcı adı + açılışta motor adı şart; motor değişikliği aynı lisansla açılır.
- Skill bu projede yazılmaz; `yapılacakskill.md` devir dosyası her fazda güncellenir (bölüm 8 ders tablosu).
- Ağır içeriği önce skill, sonra `pack` denetimi önler. Üçgen bütçesi 100.000 (ölçümle).

## Teslim döngüsü

Yardımcılar `.tools/overseer/` içinde (git dışı; `kopyala.sh <yollar>` 1. adımı yapar, yolları `son_dosyalar`'a yazar):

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

F0; F1; F2a + F2c (render, ışık, malzeme, sis, gölge, `angine run --scene sample|stress|night`); F3a (glTF, BC, paket); F4a (ışık pişirici); F5a (BVH, sorgu, karakter); F5b (katı cisim, menteşe, uyku); F6a hikaye; F6b animasyon CPU; F6c arayüz CPU; F6d silah ve hasar; F8a Voronoi kesici; F9 ses; F9b kayıt + ayarlar.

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
4. F3b: `angine pack/check/new`, yükleyici thread, serpiştirme, displacement.
5. F10 örnek oyun, API sürüm 1, `techniques.md`, bench kapısı, Linux + Windows paketi. F11 devir.
