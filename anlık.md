# Anlık durum

- Aktif modlar: gece modu + geniş mod
- Proje alt-ajan limiti (`X`): 8
- Havuzdaki thread'ler: `a424fb4504b99ffac` (Haiku, boşta), `a137c10f409719c56` (Sonnet, F0 çalışıyor)

## Konu

Kısa, hikayeli, low-poly birinci şahıs oyunlar için sıfırdan optimize motor. Yalnızca `breakable` işaretli nesneler kırılır.

## Durum

- Planlama sürüyor. Asıl kullanıcı AI ajanları; motor dokümanı onlara göre. Skill bu projede YAZILMAYACAK. `yapılacakskill.md` devir dosyası her faz sonunda güncellenir, kullanıcı başka projeye verir.
- Plan taslağı hazır: `yapılacaklar.md`, satır haritası `şema.md`.
- Seçimler: Rust + Vulkan, 427x240 iç çözünürlük, lightmap, kendi fiziğimiz, önceden kırılmış Voronoi parçaları. Voxel önerisi düştü.
- `execute` geldi (2026-12-29). F0 Sonnet'te. Commit istenmedi, yapılmadı.
- Test dünyası plana eklendi: F5'te ilk oynanabilir sürüm, her faz köşe ekler.
- Rust ve Blender bu makinede bulunamadı.

- İçerik modeli eklendi (bölüm 8.5): yapı taşı, hazır kit (ateşli silah, yakın dövüş, araba, tekne), içerik, özel sistem.
- Kullanıcı kararı: ağır içerik riskini skill önler (az poligonlu varlık yapımı), `pack` denetimi ikinci kapıdır. `yapılacakskill.md`'ye eklendi.
- Kullanıcı daha önce motor yapmadı; sistemi sade dille anlat.

- Üçgen bütçesi kullanıcı itirazıyla 25.000'den geçici 100.000'e çıktı. Kesin sayı F2 stres ölçümünden gelecek.

## Sonraki adım

1. F0 teslimini ana ajan test etsin.
2. F0 kabulü geçerse F1.
