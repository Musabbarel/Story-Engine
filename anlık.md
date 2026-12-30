# Anlık durum

Son güncelleme: 2026-12-30 05:31 (sistem saati; aşağıdaki 05:40-05:42 kayıtları saatten ileri yazılmış). Temizlik sonrası kontrol yapıldı: 3/3 çalışıyor, pencere 36,5 / 127 birim, çalışanların context'i en çok 164k. Bildirim bekleniyor. `/clear` sonrası önce bu dosyanın tamamını oku, sonra "İlk yapılacaklar"dan devam et.

- Aktif modlar: gece modu + geniş mod. **Kullanıcı kararı (30 Aralık 01:52): aynı anda en fazla 3 alt ajan** ve token verimliliği en üstte; sabah kalktığında proje kota yüzünden durmuş olmasın. Kendiliğinden pencere açma, sabah düzeltilmiş oyunu göster.
- Tam yedek (yarım işler dahil): GitHub dalı `yedek/2026-12-29-gece`.
- Proje alt-ajan limiti (`X`): 10 (dolu). Aynı anda en fazla 3 çalışır (kullanıcı kararı).

## İlk yapılacaklar (/clear sonrası)

Overseer 05:42'de kendini ikinci kez temizledi (context 300k, token tasarrufu; compact sayısı 0). Kullanıcı gece modunun sürmesini istedi.

1. `kota.py` ve `context.py` çalıştır. 400k sınırı Claude'da kanıtlandı: Opus-2 05:09'da 346k'den 84k'ye indi, sayaç `~/.agents/context-guard/` içinde. Gemini kancası 06:12'de Carbon-2 koşusunda çalışırken görüldü ve context boyunu doğru okudu (94k); durdurma anı (380k) henüz yaşanmadı.
2. **Sabah (kullanıcı dönünce) sun:** düzeltilmiş oyunu pencerede aç, kısa gece özeti ver, gece modunu sor. Pencerede birlikte denenecek: tekerlek, 30 FPS, çömelme, gamepad, ses. Kalıcı kopyadan derle: `git archive HEAD` ile `target/oynanis/src` (yeni boş klasör), `cargo build --release -p angine-game`; `--record` ile başlat (`/tmp` içindeki kopya yolu ikiliye gömülür, yeniden başlatmada kaybolur). Kullanıcının istekleri: `yapılacaklar.md` "Kullanıcı geri bildirimi" (G1-G6). FPS cevabı: kaydında oyundan gelen takılma bulunmadı, düşüş ajanların derlemesindendi; boş makinede oynayıp doğrulasın.
3. (05:42) G1 + G2 ve patlayıcı testleri commit cc859df. Çalışanlar (3/3): Sonnet-2 (05:40, patlayıcı 5 hatası + oyuna bağlama; `engine/src/combat/`, `game/`), Astra-1 (05:24, G4 kollar + `item_grenade`, `barrel_01-04`; `pack/examples/test_assets.rs`, glb'ler, `hands.ron`), Opus-2 (F7 araç fiziği; `engine/src/vehicle/`, `physics/{bodies,body,shape}.rs`, `error.rs` araç satırları). Teslimde: HEAD'den temiz kopya + yalnızca o ajanın dosyaları, `bash .tools/overseer/dogrula.sh '<ek komutlar>'` (arka planda, `t3_background_wait`), sonra `temizden.py` + `yedek_sec.sh`. `error.rs` ve `errors.md` ortak: başkasının satırını çıkar, `angine explain --markdown` ile yeniden üret. Sonra: F7 oyuna bağlama (Sonnet), G5 `angine new game`, F2b parçacık hızı (Carbon-2), araçların bağımsız testi (Neon-1 veya Astra-2).
4. 05:47 zamanlanmış görev geldi: Gemini kotası açılmış olmalı, ama 3/3 dolu olduğu için iş başlatılmadı. Patlayıcı bağımsız testi zaten bitti (Astra-2). İlk yer boşalınca: Carbon-2, F2b hız (`freshContext: true`). İlk Gemini koşusunda `context-guard` kancasını doğrula. Claude penceresi 07:32'de sıfırlanır; 05:42'de 35 birim kullanılmış.
5. Ajanlar durunca ve oyun penceresi kapanınca boş makinede ölç: `test-dunyasi` kare %1, `bodies_bench`, gece sokağı.

## Kota planı (gece)

- `python3 .tools/overseer/kota.py`: Claude 5 saatlik pencere tahmini. Son pencere 127 birimde doldu. 01:58'de 107 birim, pencere 02:32'de sıfırlanır. Durmadan çalışmak için hız en çok 25 birim/saat olmalı (üç Claude ajanı + overseer 32 idi).
- Kural: 02:32'den sonra aynı anda en fazla 2 Claude ajanı (Opus + Sonnet). Üçüncü yer Astra (05:05) veya Gemini (05:45) içindir. Her teslimde ve yeni görevden önce `kota.py`: pencere kullanımı 100'ü geçtiyse sıfırlanmaya kadar yeni Claude işi başlatma.
- Kota keserse: T3 zamanlayıcısı overseer'ı uyandırır (02:37 tek sefer, sonra 50 dakikada bir: `scheduled-task:863fcf12-3b93-4277-aa85-c35c908ce26c`). Gece modu kapanınca bu görevi sil.
- Overseer kısa çalışır: bildirim gelmeden yoklama yok, çıktı kısa, raporlar kısa istenir.

## Ajan havuzu

Thread kimliği = `thread:delegated-task:command%3Amcp%3A31dc8eb9-b78a-40f4-9ed5-bbd3957e14ef%3Adelegate-task%3A` + aşağıdaki son ek. Her iş, yarım iş dahil, `t3_thread_send(threadId, freshContext: true)` ile başlar; yarım işte dosyaları, kalan hatayı ve bilinenleri kısa devir notu olarak yaz. `mode: "auto"` yalnızca birkaç dakikalık küçük düzeltme içindir: eski sohbet her adımda yeniden okunur (Carbon-1: temizken 2,1M, sürdürülünce 6,9M girdi token'ı).

| Ad | Model | Son ek | Durum |
|---|---|---|---|
| Opus-1 | Opus 5.6 medium | `82e85dcc-887a-4e60-8597-56d7bc858363` | ÇALIŞIYOR (07:05, temiz bağlamla): F2b parçacık hızını bitirme ve inceleme, iş kopyası `/tmp/angine-f2b-work` |
| Opus-2 | Opus 5.6 medium | `7b06608f-8077-456a-beeb-2529fc2236c6` | Boşta. F7 araç fiziği teslim (06:54); G3+G4 commitinden sonra temiz kopyada doğrula, commit et (`touch` fizik çekirdeği değişti: `play_stress` de koş) |
| Sonnet-2 | Sonnet 5.6 medium | `12fee3ea-f2c1-4c33-b552-205648423162` | ÇALIŞIYOR (06:58, temiz bağlamla): F7 araçları oyuna bağlama (Avlu / Yol / Göl). Önceki teslimi (G3) temiz kopyada `target/temiz_kopya.ja6S`, 530 test geçti, `play_stress` + `tour` sürüyor; sonra G4 ile commit |
| Astra-2 | codex gpt-6.3-astra medium | `894884bf-d31c-476f-9722-8d55350358b8` | ÇALIŞIYOR (06:50, temiz bağlamla): F8b kırılma bağımsız testi, `engine/tests/fracture_stress.rs` |
| Astra-1 | codex gpt-6.3-astra medium | `301edf22-9bed-496d-aaa0-9b6943a6a1f5` | Boşta. G4 teslim, Sonnet-2 ile birlikte commit edilecek (`hands.ron` `release` olayına muhtaç) |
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
- İsim, logo, lisans metni motor bitince. "angine" geçici ad. Depo onaysız herkese açılmaz.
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
