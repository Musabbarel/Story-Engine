# Anlık durum

Son güncelleme: 2026-12-30 00:35. `/clear` sonrası önce bu dosyanın tamamını oku, sonra "İlk yapılacaklar"dan devam et.

- Aktif modlar: gece modu + geniş mod. Kullanıcı 30 Aralık 00:23'te "biraz daha gece modundan devam et, ben geleceğim, o zaman testi yaparız" dedi. Dönünce: `cargo run --release -p angine-game` ekranında açılacak ve mod sorulacak. Kendiliğinden pencere açma.
- Tam yedek (yarım işler dahil): GitHub dalı `yedek/2026-12-29-gece`.
- Proje alt-ajan limiti (`X`): 10 (dolu). Aynı anda en fazla 5 çalışır.

## İlk yapılacaklar (/clear sonrası)

1. Çalışan 4 ajanın durumuna `t3_thread_list` (`includeSubagents: true`) ile BİR kez bak. Bitenin raporunu `t3_thread_read` ile oku. Çalışanları yoklama, biterken bildirim gelir.
2. Bitenleri aşağıdaki "Teslim döngüsü" ile test et, commit et, yeni iş ver.
3. Gemini kotası yaklaşık 00:40'ta (30 Aralık) açılır. O zaman Carbon-1 (F7) ve Carbon-2 (F2b) yarım işini `mode: "auto"` ile sürdür; biri bitince Neon-1'e bağımsız test ver. Kendiliğinden bildirim gelmez.
4. `error.rs` içindeki `VEHICLE_*` satırları Carbon-1'in, commit edilmedi.

## Ajan havuzu

Thread kimliği = `thread:delegated-task:command%3Amcp%3A31dc8eb9-b78a-40f4-9ed5-bbd3957e14ef%3Adelegate-task%3A` + aşağıdaki son ek. Yeni iş: `t3_thread_send(threadId, freshContext: true)`. Yarım işi sürdürme: `mode: "auto"`.

| Ad | Model | Son ek | Durum |
|---|---|---|---|
| Opus-1 | Opus 5.6 medium | `82e85dcc-887a-4e60-8597-56d7bc858363` | ÇALIŞIYOR (23:32): F2d-2 saydam yüzey (cam), `load_level` ışık bölümü, parçacık ışığı, 1080p GPU 5,5 ms -> 5 ms. F2d\'yi teslim etti |
| Opus-2 | Opus 5.6 medium | `7b06608f-8077-456a-beeb-2529fc2236c6` | Boşta. F5b kabul edildi, commit edildi |
| Sonnet-2 | Sonnet 5.6 medium | `12fee3ea-f2c1-4c33-b552-205648423162` | ÇALIŞIYOR (00:25): F10 parçaları (`errors.md`/`costs.md` üretimi, `bench` gerileme kapısı, `angine new`). `test-dunyasi` teslim edildi, overseer test ediyor |
| Astra-2 | codex gpt-6.3-astra medium | `894884bf-d31c-476f-9722-8d55350358b8` | Boşta. F8b commit edildi (overseer düzeltmesiyle, sınır 64) |
| Astra-1 | codex gpt-6.3-astra medium | `301edf22-9bed-496d-aaa0-9b6943a6a1f5` | Boşta. Tam kayıt işini teslim etti, overseer test ediyor |
| Neon-1 | antigravity gemini-4-neon medium | `307594b8-f043-4538-b577-12e90285769e` | Boşta. Bağımsız F6 testini teslim etti (2 küçük hata, overseer düzeltti) |
| Carbon-1 | antigravity gemini-4-carbon medium | `7ee6eb53-c913-449e-bedf-40f8791fa0e4` | DURDU, Gemini kotası (00:40): yarım kaldı, F7 araba, tekne, dönen yol |
| Carbon-2 | antigravity gemini-4-carbon medium | `0b73d8b9-1504-40a8-9dd3-3067330f6a27` | DURDU, Gemini kotası (00:40): yarım kaldı, F2b parçacık hızlandırma |
| Haiku | yerel ajan | `a424fb4504b99ffac` | Boşta, yalnızca araştırma |
| Sonnet-1 | yerel ajan | `a137c10f409719c56` | Bağlamı dolu, iş verme |

Yerel ajanlara `/clear` sonrası ulaşılamayabilir.

## Kullanıcı kuralları (bu projede verdiği)

- Gemini: aynı anda en fazla 2 ajan (Carbon + Neon toplam), hepsi `medium`.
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



- Carbon-2'ye söyle: `Particles::pack` içinde `let f = &self.emitters.get(id).unwrap().effect;` satırı değişti.
- Boş makinede ölç: oyun adımı `e660d52` ile karşılaştır (Sonnet-2 yoğun adımlarda %10 yavaşlama ihtimali yazdı).
- `test-dunyasi` commit edildi. Pencereli duman testi yapılmadı: kullanıcı dönünce birlikte (fare yakalama, odak, ses, gamepad).
- Tam kayıt (Astra-1: `Bodies` durumu, `game/src/save.rs`): temiz kopya `scratchpad/ky_yol`, test `ky.sh`, liste `ky_list`. Overseer `bodies/save.rs` içinde üçgen aramasını kümeye çevirdi. Geçerse commit et.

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
