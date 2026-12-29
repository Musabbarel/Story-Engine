# Anlık durum

Son güncelleme: 2026-12-29 19:46. `/clear` sonrası önce bu dosyanın tamamını oku, sonra "İlk yapılacaklar"dan devam et.

- Aktif modlar: gece modu + geniş mod
- Proje alt-ajan limiti (`X`): 10 (dolu). Aynı anda en fazla 5 çalışır.

## İlk yapılacaklar (/clear sonrası)

1. Çalışan 4 ajanın durumuna `t3_thread_list` (`includeSubagents: true`) ile BİR kez bak. Bitenin raporunu `t3_thread_read` ile oku. Çalışanları yoklama, biterken bildirim gelir.
2. Bitenleri aşağıdaki "Teslim döngüsü" ile test et, commit et, yeni iş ver.
3. Saat 19:46'yı geçtiyse Gemini kotası açılmıştır: Neon-1'e bağımsız test ver (aşağıda). Alarm `/clear` ile kaybolmuş olabilir.
4. Parçacık sistemi commit edilmedi: testleri geçiyor ama hızı hedefin altında (aşağıda).

## Ajan havuzu

Thread kimliği = `thread:delegated-task:command%3Amcp%3A31dc8eb9-b78a-40f4-9ed5-bbd3957e14ef%3Adelegate-task%3A` + aşağıdaki son ek. Yeni iş: `t3_thread_send(threadId, freshContext: true)`. Yarım işi sürdürme: `mode: "auto"`.

| Ad | Model | Son ek | Durum |
|---|---|---|---|
| Opus-1 | Opus 5.6 medium | `82e85dcc-887a-4e60-8597-56d7bc858363` | ÇALIŞIYOR: F2d (arayüz, skinned karakter, el katmanı, paket yükleme, bloom + LUT, 2 LOD, parçacık çizimi) |
| Opus-2 | Opus 5.6 medium | `7b06608f-8077-456a-beeb-2529fc2236c6` | Boşta. F5b teslim etti; overseer temiz kopyada test ediyor (yol: `.tools/overseer/son_temiz`). Geçerse commit et: `engine/src/physics engine/examples/{physics,physics_bench,bodies_bench}.rs docs/ai/physics.md bench Cargo.lock AGENTS.md`. Ajan ölçümü: 128 uyanık cisim 0,58-0,87 ms (yük 5-8), Rapier 1,1-1,5 kat hızlı |
| Sonnet-2 | Sonnet 5.6 medium | `12fee3ea-f2c1-4c33-b552-205648423162` | ÇALIŞIYOR: Talk/React hatası düzeltildi; şimdi F6e F5b uyarlaması (`Bodies`) ve `lib.rs` satırı. Bitince F5b üstünde temiz kopyada test et, commit et |
| Astra-2 | codex gpt-6.3-astra medium | `894884bf-d31c-476f-9722-8d55350358b8` | Boşta. F4a leke düzeltmesini teslim etti; görüntü kabul edildi (lekeler gitti, sokak biraz loş). Temiz kopyada test sürüyor; geçerse `pack docs/ai/baking.md` commit et (F5b'den sonra) |
| Astra-1 | codex gpt-6.3-astra medium | `301edf22-9bed-496d-aaa0-9b6943a6a1f5` | Boşta. F2b parçacık teslim etti |
| Neon-1 | antigravity gemini-4-neon medium | `307594b8-f043-4538-b577-12e90285769e` | ÇALIŞIYOR: bağımsız test (hikaye, silah, kayıt, animasyon, ses, arayüz) |
| Carbon-1 | antigravity gemini-4-carbon medium | `7ee6eb53-c913-449e-bedf-40f8791fa0e4` | Boşta. Sıradaki: F8b (F5b commit edilince) |
| Carbon-2 | antigravity gemini-4-carbon medium | `0b73d8b9-1504-40a8-9dd3-3067330f6a27` | ÇALIŞIYOR: F2b parçacık hızlandırma |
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
3. `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, ölçüm, resimlere bak.
4. Commit: `python3 .tools/overseer/temizden.py <yollar>` test edilen dosyaları index'e koyar; `.tools/overseer/yedek_sec.sh "mesaj" <plan dosyaları>` commit + push + doğrulama yapar. Paylaşılan dosyalarda (lib.rs, error.rs, AGENTS.md, Cargo.toml/lock) başkasının yarım satırını katma.
5. `yapılacaklar.md` işaretle, `python3 .tools/overseer/map.py` (şema satırları), `yapılacakskill.md` dersi, `logbook.md` kaydı.
- Ajanlara ortak kurallar: `target/AGENT_RULES.md` (yedek `.tools/overseer/AGENT_RULES.md`). Görev metninde önce onu okut.
- `rm -rf $DEGISKEN/...` güvenlik denetimine takılır; silme yerine yeni klasör aç.
- Release: `cargo build --release`; yayın: `--profile dist`. Vulkan doğrulama: `VK_ADD_LAYER_PATH=$PWD/.tools/vvl/usr/share/vulkan/explicit_layer.d LD_LIBRARY_PATH=$PWD/.tools/vvl/usr/lib`.
- Push HTTPS + `gh auth git-credential` ile; SSH `origin` çalışmıyor.

## Biten ve GitHub'da olan (son: 163c111)

F0; F1; F2a + F2c (render, ışık, malzeme, sis, gölge, `angine run --scene sample|stress|night`); F3a (glTF, BC, paket); F5a (BVH, sorgu, karakter); F6a hikaye; F6b animasyon CPU; F6c arayüz CPU; F6d silah ve hasar; F8a Voronoi kesici; F9 ses; F9b kayıt + ayarlar.

## Commit edilmeyen teslim

- F2b parçacık (Astra-1): `engine/src/particles/`, `engine/examples/particles*`, `docs/ai/particles.md`. 6 testi temiz kopyada geçti, görseller iyi. 4096 parçacık ortalama 1,25 ms (yük 19), hedef 0,3 ms: TUTMUYOR. Şüpheli yer: `pack()` içinde parçacık başına renk/boyut anahtarı örnekleme ve sıralama. Önce boş makinede ölç, sonra Carbon-2'ye (Gemini kotası açılınca) veya Astra-1'e hızlandırt (efekt başına önceden hesaplı 32-64 basamaklı tablo). Biçim sabit: 28 bayt.

## Açık sorunlar

- Gece sokağı hepsi açık: 720p GPU %1 kare 4,9 ms; 1080p 5,0-5,25 ms (sınır 5). LOD ile F2d'de düşecek.
- CPU %1 kare ve kare takılmaları yalnızca ajanlar derlerken ölçüldü. Boş makinede yeniden ölç.
- Testler uzun: fizik (F5b'de kısalacak), `engine/tests/save.rs` 17-35 s.
- `pack` humanoid kemik listesi yer tutucu (Quaternius adayı).
- F2d paket okuyucuyu taşıyabilir; F4a'nın yeni bölümleriyle birleşmeyi kontrol et.

## Sıradaki işler

0. F5b ölçümü bitince gece sokağını kullanıcının ekranında aç. Test dünyasında F5b test sahnelerini de (10 kutuluk kule, 128 cisimlik yığın, menteşeli kapı, iten karakter) pencerede göster.
1. **Test dünyası, ilk oynanabilir sürüm:** F5b + F2d bitince. `game/` içinde ana döngü (girdi, 60 Hz adım, fizik, hikaye, ses, çizim, arayüz) + düz alan: yürüme, basamak, rampa, kutular, kapı, atış hedefi, FPS paneli, tuş listesi, sıfırlama. Bitince kullanıcının ekranında aç.
2. Neon-1 bağımsız test: hikaye, arayüz, kayıt, silah, animasyon, ses; önce yalnızca dokümanla temiz ajan testi, sonra zorlama.
3. Carbon: F8b çalışırken kırılma (F5b sonrası). F7 araba ve tekne (F5b sonrası).
4. F3b: `angine pack/check/new`, yükleyici thread, serpiştirme, displacement.
5. F10 örnek oyun, API sürüm 1, `techniques.md`, bench kapısı, Linux + Windows paketi. F11 devir.
