# Anlık durum

- Aktif modlar: gece modu + geniş mod
- Proje alt-ajan limiti (`X`): 10 (kullanıcı kararı; hepsi birden çalışmaz, aynı anda en fazla 5)
- Havuzdaki thread'ler (10/10, dolu):
  - Haiku: yerel ajan `a424fb4504b99ffac`, boşta
  - Sonnet: yerel ajan `a137c10f409719c56`, F9 ses GEÇTİ, boşta (bağlamı çok dolu, yeni iş verme)
  - Carbon-1: `thread:delegated-task:command%3Amcp%3A31dc8eb9-b78a-40f4-9ed5-bbd3957e14ef%3Adelegate-task%3A7ee6eb53-c913-449e-bedf-40f8791fa0e4`, KOTA DOLU (yenilenme yaklaşık 2026-12-29 19:45)
  - Carbon-2: `thread:delegated-task:command%3Amcp%3A31dc8eb9-b78a-40f4-9ed5-bbd3957e14ef%3Adelegate-task%3A0b73d8b9-1504-40a8-9dd3-3067330f6a27`, KOTA DOLU
  - Opus-1: `thread:delegated-task:command%3Amcp%3A31dc8eb9-b78a-40f4-9ed5-bbd3957e14ef%3Adelegate-task%3A82e85dcc-887a-4e60-8597-56d7bc858363`, F2c GEÇTİ; F2d yazı, karakter, bloom, LOD çizimi
  - Opus-2: `thread:delegated-task:command%3Amcp%3A31dc8eb9-b78a-40f4-9ed5-bbd3957e14ef%3Adelegate-task%3A7b06608f-8077-456a-beeb-2529fc2236c6`, F5a GEÇTİ; F5b cisimler
  - Sonnet-2: `thread:delegated-task:command%3Amcp%3A31dc8eb9-b78a-40f4-9ed5-bbd3957e14ef%3Adelegate-task%3A12fee3ea-f2c1-4c33-b552-205648423162`, F6d silah GEÇTİ; F6e NPC
  - Astra-1: `thread:delegated-task:command%3Amcp%3A31dc8eb9-b78a-40f4-9ed5-bbd3957e14ef%3Adelegate-task%3A301edf22-9bed-496d-aaa0-9b6943a6a1f5` (medium), animasyon ve F6c arayüz GEÇTİ; F2b parçacık YARIM, Codex kotası doldu (18:54)
  - Astra-2: `thread:delegated-task:command%3Amcp%3A31dc8eb9-b78a-40f4-9ed5-bbd3957e14ef%3Adelegate-task%3A894884bf-d31c-476f-9722-8d55350358b8` (medium), F8a GEÇTİ; F4a ışık pişirici YARIM, Codex kotası doldu, 18:54'te yenilenir; aynı thread'e `t3_thread_send` ile devam ettir
  - Neon-1: `thread:delegated-task:command%3Amcp%3A31dc8eb9-b78a-40f4-9ed5-bbd3957e14ef%3Adelegate-task%3A307594b8-f043-4538-b577-12e90285769e`, KOTA DOLU (aynı Gemini kotası)

## Konu

Kısa, hikayeli, low-poly birinci şahıs oyunlar için sıfırdan optimize motor. Yalnızca `breakable` işaretli nesneler kırılır.

## Durum

- Planlama sürüyor. Asıl kullanıcı AI ajanları; motor dokümanı onlara göre. Skill bu projede YAZILMAYACAK. `yapılacakskill.md` devir dosyası her faz sonunda güncellenir, kullanıcı başka projeye verir.
- Plan taslağı hazır: `yapılacaklar.md`, satır haritası `şema.md`.
- Seçimler: Rust + Vulkan, 427x240 iç çözünürlük, lightmap, kendi fiziğimiz, önceden kırılmış Voronoi parçaları. Voxel önerisi düştü.
- F0 ve F1 GEÇTİ, yüklendi (4cb8d70). F2a GEÇTİ. F2c (Opus-1), F5a (Opus-2), F9 ses (Sonnet), F3a varlık hattı (Sonnet-2) paralel. F6a hikaye GEÇTİ, Neon bağımsız testi bekliyor.
- Test dünyası plana eklendi: F5'te ilk oynanabilir sürüm, her faz köşe ekler.
- Rust ve Blender bu makinede bulunamadı.

- İçerik modeli eklendi (bölüm 8.5): yapı taşı, hazır kit (ateşli silah, yakın dövüş, araba, tekne), içerik, özel sistem.
- Kullanıcı kararı: ağır içerik riskini skill önler (az poligonlu varlık yapımı), `pack` denetimi ikinci kapıdır. `yapılacakskill.md`'ye eklendi.
- Kullanıcı daha önce motor yapmadı; sistemi sade dille anlat.

- Üçgen bütçesi 100.000 (F2a ölçümü: GPU ort. 1,1 ms, %1 kare 3,5 ms).

- Görsel teknik desteği eklendi (bölüm 8.6): normal map, sade PBR, bloom, LUT, akış dokusu, özel shader, `techniques.md`. Hepsi seçmeli.

- Kullanıcı 3B testleri ekranda izlemek istiyor: 3B teslimleri pencerede de aç (`angine run --scene`, yoksa `bench --scene stress`).

- Lisans kararı: oyun satılabilir ve kapalı kalabilir; yapımcı adı + açılışta motor adı şart; motor değişikliği aynı lisansla açılır. İsim, logo ve lisans metni motor bitince (kullanıcı kararı); yön `yapılacaklar.md` Lisans bölümünde. Depo onaysız herkese açılmaz.

## Sonraki adım

1. Gelen teslimi temiz kopyada test et, yalnızca biten dosyaları commit'le (diğer ajanların yarım işini katma).
2. F2a sonrası: F2b efektler (Sonnet), F2c malzeme (Carbon). F5a sonrası: F5b cisimler (Carbon-2), mermi (Sonnet), test dünyası.

## Gece modu notları

- Döngü: alt ajan teslim eder, ana ajan testleri kendisi çalıştırır, kabul geçerse commit + push, sonraki faz. Onay sorulmaz.
- `delegate_task` hedefleri: Neon = `antigravity` / `gemini-4-neon`, Carbon = `antigravity` / `gemini-4-carbon`, Astra = `codex` / `gpt-6.3-astra`. Sonnet ve Haiku: yerel `Agent`.
- Push: `https://github.com/Musabbarel/ai-angine.git`, `gh auth git-credential` ile. SSH `origin` host key hatası veriyor. Commit kimliği ortam değişkeniyle GitHub noreply adresi.
- İlk yedek: 24a6cef.
- Vulkan doğrulama katmanı `.tools/vvl` içinde (git dışı, Arch imzası doğrulandı). Kullanım: `VK_ADD_LAYER_PATH=$PWD/.tools/vvl/usr/share/vulkan/explicit_layer.d LD_LIBRARY_PATH=$PWD/.tools/vvl/usr/lib ./target/debug/angine bench --frames 120`
- Cargo PATH'te değil: `export PATH=$HOME/.cargo/bin:$PATH`
- Eski iş tarifleri: scratchpad `briefs/F2a.md`, `briefs/F5a.md`. Kota bitince Neon'a F2/F5 bağımsız testi verilecek; o zamana kadar Sol 6.3 veya Sonnet.
- Gemini kuralı (kullanıcı kararı): aynı anda en fazla 2 Gemini ajanı (Carbon + Neon toplam), hepsi `medium`.
- Sıradaki bağımsız işler: F3 doku sıkıştırma + glTF okuma, F8 Voronoi kesici (Carbon). Havuzda 2 yer kaldı, biri Astra'ya ayrıldı.
- Astra kuralı (kullanıcı kararı): kod da yazabilir, `medium`, aynı anda en fazla 2. Bekleyen bağımsız iş varsa boş yere hemen Astra verilir. Sırada: hikaye bağımsız testi, F8 Voronoi kesici, F9 kayıt dosyası.
- Ortak ajan kuralları: `target/AGENT_RULES.md` (yedeği scratchpad `kurallar.md`). Temiz kopya her zaman ayrı `CARGO_TARGET_DIR` ister.
- `pack/examples/fracture.rs` yeni render API'sini kullanıyor; F2c ile birlikte commit edilecek (scratchpad `fracture_ornek.rs`).
- Codex kotası açılınca Astra'lar teker teker: önce Astra-1 parçacık (kısa kaldı), bitince Astra-2 F4a ışık pişirici. 18:56 alarmı kurulu.
