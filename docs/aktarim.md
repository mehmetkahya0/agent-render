# Blender ve glTF ile sahne aktarımı

Render almak için Blender kurulumu gerekmez. Kaynak dosya `.blend` ise burada anlatılan tek dosyalık eklentiyi Blender tarafında kullanın. Mevcut `.glb` veya `.gltf` dosyalarını doğrudan `open` ile açabilirsiniz.

## Blender'dan GLB oluşturma

**Menüden** — Blender ayarlarında Add-ons bölümünü açın. Install from Disk ile [agent_render_export.py](../blender/agent_render_export.py) dosyasını seçip etkinleştirin. Sahneyi açın, istediğiniz kareye gidin ve **File → Export → Agent Render (.glb)** komutunu kullanın. Blender 5.1.2 ve 5.3.0 ile denendi.

**PowerShell'den** — Eklentiyi kurmadan da çalıştırabilirsiniz. Paket klasöründen çalıştırın ve dosya yollarını kendi bilgisayarınıza göre düzenleyin.

```powershell
$blender = 'C:\Program Files\Blender Foundation\Blender 5.1\blender.exe'
& $blender -b --factory-startup --disable-autoexec 'D:\modeller\lamba.blend' --python-exit-code 1 -P '.\blender\agent_render_export.py' -- 'D:\modeller\lamba.glb'
if ($LASTEXITCODE) { throw 'Blender aktarımı başarısız oldu' }
```

Komutun çıktısında `path`, `frame` ve `warnings` içeren bir JSON satırı bulunur. Blender'ın standart glTF aracı alan ışıkları için `Unsupported light source AREA` uyarısı verebilir. Eklenti aktarımın ikinci adımında alan ışığını GLB içindeki `extras.agent_render` bölümüne yazar.

## Açma, kontrol etme ve kaydetme

```powershell
$env:AGENT_RENDER_SESSION = 'lamba'
.\agent-render.exe open 'path=D:\modeller\lamba.glb'
.\agent-render.exe inspect target=camera
.\agent-render.exe inspect target=environment
.\agent-render.exe render width=1920 height=1080 'out=D:\modeller\lamba.png'
.\agent-render.exe export 'path=D:\modeller\lamba-son.glb'
.\agent-render.exe stop
```

Örnekte sahnenin etkin bir kamerası olduğu varsayılıyor. Aynı kadraj için Blender'daki görüntü oranını kullanın. `open` oturumun önceki sahnesini değiştirir. Korunacak çalışmaları önce `export` ile kaydedin. Var olan bir GLB'ye yazarsanız başarılı aktarımın sonunda o dosyanın içeriği değiştirilir. Özgün `.blend` dosyasını ayrıca saklayın.

`open` yanıtındaki `active_camera`, `lights` ve `warnings` alanlarını kontrol edin. İsimleri görmek için `inspect`, ışığın boyutunu ve gücünü doğrulamak için örneğin `inspect target=Area` kullanın. Boş veya tekrarlanan adlara araç benzersiz etiketler atar. Sahnedeki mevcut `Cube.001` adı korunur.

## Neler taşınır?

| İçerik | Aktarım davranışı |
|---|---|
| Geometri | Etkin sahne, geçerli kare, render için görünür nesneler ve glTF aracının uygulayabildiği değiştiriciler. Bir Blender birimi bir metre sayılır. Yukarı yön Y olur. |
| Malzeme | glTF uyumlu Principled BSDF, taban rengi, metalik, pürüzlülük, normal, ışınım, geçirgenlik, kırılma indisi, vernik ve yansıma özellikleri. En çok iki UV kümesi desteklenir. |
| Kamera | Perspektif veya ortografik kamera ve etkin kamera seçimi. Perspektifte odak uzaklığına göre alan derinliği ve dairesel diyafram. Lens kaydırması ve özel diyafram şekilleri yaklaşık sonuç verir. |
| Işık | Nokta, spot, güneş ve dikdörtgen alan ışığı. Alan ışığının nesne ölçeği boyutlara yansır. Disk ve elips dikdörtgene çevrilir. Alan ışığının yayılımı 180° kabul edilir. |
| Ortam | Sabit renk ve şiddet. HDRI veya düğüm bağlantılı arka plan için uyarı verilir. Gerekirse `set target=environment "color=[0.08,0.08,0.08]" strength=1` ile ayarlayın. |

Alan ışıkları, alan derinliği, etkin kamera ve ortam gibi özellikleri agent-render özel GLB alanlarından okur. Standart glTF okuyucuları bu bilgileri kullanmayabilir. `export` ile başka bir programa aktarırken özellikle gizli nesneleri, ışıkları ve materyal uyarılarını kontrol edin.

## Sınırlar ve sorun giderme

- **Prosedürel malzemeler** otomatik olarak dokuya çevrilmez. Düğüm grupları, Noise, Voronoi, Color Ramp ve özel gölgelendiriciler sonuçta farklı görünebilir. Gerekli kanalları dışa aktarmadan önce UV dokularına işleyip Principled BSDF'e bağlayın. Eklentinin uyarıları olası kayıpları gösterir ve tüm malzeme ağlarını değerlendirmez.
- **Eksik UV** için araç `missing_uv` uyarısı verir. `export`, GLB okuyucularıyla uyum için eksik katmana sabit koordinat yazar. Bu işlem doku açılımı üretmez. Yüzey tek renk görünüyorsa kaynak modelde UV açılımı yapın. Normal haritasının teğet uzayı okuyan uygulamada hesaplandığından uygulamalar arasında fark olabilir.
- **Animasyon, iskelet, şekil anahtarı, parçacık ve simülasyon** için tam aktarım beklemeyin. Gerekli görünümü sabit bir ağ olarak hazırlayın. Bağlı koleksiyon örneklerini tekil nesnelere çevirmek, aynı adlı ışık ve kameraların karışmasını önler.
- **Renk karşılaştırması** için aynı pozlama, AgX ve Look ayarını kullanın. Yerleşik AgX ile karşılaştırırken Blender'da `Look = None` seçin. Renk yönetimi ve çözünürlük render sırasında ayrıca ayarlanır.
- **Dış kaynaklı glTF** dosyalarının göreli dosya yolları model klasörünün içinde kalmalıdır. Alt klasörler ve gömülü veriler kullanılabilir. Ağ adresleri, mutlak yollar ve `..` bileşenleri kabul edilmez. Görseller için PNG, JPEG ve WebP kullanın. Dosyaları birlikte taşımak için gömülü dokulu GLB'yi tercih edin.
- **Uyumluluk** için Draco ve Meshopt sıkıştırmasını kapatın. Zorunlu bir uzantı desteklenmiyorsa `unsupported_extension` döner. Tek bir veri dizisinin bellekte açılmış ara gösterimi 512 MiB, bir nesnenin üst düğüm sayısı 256 ile sınırlıdır. GLB dosya boyutu 4 GiB'ın altında olmalıdır.
