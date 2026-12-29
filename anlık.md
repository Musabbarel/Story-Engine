# Anlık durum

- Aktif modlar: gece modu + geniş mod
- Proje alt-ajan limiti (`X`): 8
- Havuzdaki thread'ler: `a424fb4504b99ffac` (Haiku, boşta), `a137c10f409719c56` (Sonnet, boşta), `F1 sistem kaydı ve olaylar` delegate (Carbon-1, F2a render temeli; childThreadId sonu `7ee6eb53-c913-449e-bedf-40f8791fa0e4`)

## Konu

Kısa, hikayeli, low-poly birinci şahıs oyunlar için sıfırdan optimize motor. Yalnızca `breakable` işaretli nesneler kırılır.

## Durum

- Planlama sürüyor. Asıl kullanıcı AI ajanları; motor dokümanı onlara göre. Skill bu projede YAZILMAYACAK. `yapılacakskill.md` devir dosyası her faz sonunda güncellenir, kullanıcı başka projeye verir.
- Plan taslağı hazır: `yapılacaklar.md`, satır haritası `şema.md`.
- Seçimler: Rust + Vulkan, 427x240 iç çözünürlük, lightmap, kendi fiziğimiz, önceden kırılmış Voronoi parçaları. Voxel önerisi düştü.
- F0 GEÇTİ. F1 kodu GEÇTİ, bağımsız Neon testi sürüyor. F2a (Carbon-1), F5a (Carbon-2) paralel.
- Test dünyası plana eklendi: F5'te ilk oynanabilir sürüm, her faz köşe ekler.
- Rust ve Blender bu makinede bulunamadı.

- İçerik modeli eklendi (bölüm 8.5): yapı taşı, hazır kit (ateşli silah, yakın dövüş, araba, tekne), içerik, özel sistem.
- Kullanıcı kararı: ağır içerik riskini skill önler (az poligonlu varlık yapımı), `pack` denetimi ikinci kapıdır. `yapılacakskill.md`'ye eklendi.
- Kullanıcı daha önce motor yapmadı; sistemi sade dille anlat.

- Üçgen bütçesi kullanıcı itirazıyla 25.000'den geçici 100.000'e çıktı. Kesin sayı F2 stres ölçümünden gelecek.

- Görsel teknik desteği eklendi (bölüm 8.6): normal map, sade PBR, bloom, LUT, akış dokusu, özel shader, `techniques.md`. Hepsi seçmeli.

## Sonraki adım

1. Neon raporundaki API/doküman hatalarını düzelttir.
2. F2a sonrası: F2b efektler (Sonnet), F2c malzeme (Carbon). F5a sonrası: F5b cisimler (Carbon-2), mermi (Sonnet), test dünyası.

## Gece modu notları

- Döngü: alt ajan teslim eder, ana ajan testleri kendisi çalıştırır, kabul geçerse commit + push, sonraki faz. Onay sorulmaz.
- `delegate_task` hedefleri: Neon = `antigravity` / `gemini-4-neon`, Carbon = `antigravity` / `gemini-4-carbon`, Astra = `codex` / `gpt-6.3-astra`. Sonnet ve Haiku: yerel `Agent`.
- Push: `https://github.com/Musabbarel/ai-angine.git`, `gh auth git-credential` ile. SSH `origin` host key hatası veriyor. Commit kimliği ortam değişkeniyle GitHub noreply adresi.
- İlk yedek: 24a6cef.
- Vulkan doğrulama katmanı `.tools/vvl` içinde (git dışı, Arch imzası doğrulandı). Kullanım: `VK_ADD_LAYER_PATH=$PWD/.tools/vvl/usr/share/vulkan/explicit_layer.d LD_LIBRARY_PATH=$PWD/.tools/vvl/usr/lib ./target/debug/angine bench --frames 120`
- Cargo PATH'te değil: `export PATH=$HOME/.cargo/bin:$PATH`
