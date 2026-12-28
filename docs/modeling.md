# Komutlarla katı modelleme

Ölçüler metre, açılar derecedir. Y ekseni yukarı bakar. Kutunun merkezi ve silindirin orta noktası kendi yerel başlangıç noktalarıdır. Silindirin ekseni yerel Y yönüdür.

## İki delikli bağlantı plakası

PowerShell'de paketin bulunduğu klasörden çalıştırın. Örnek ayrı bir veri klasörü kullanır. PNG ve GLB çıktıları çalıştığınız klasöre yazılır. Sonraki örnekler için aynı PowerShell oturumunda kalın.

```powershell
$oncekiVeriKlasoru = $env:AGENT_RENDER_DATA
$env:AGENT_RENDER_DATA = Join-Path $env:TEMP ([guid]::NewGuid().ToString())
.\agent-render.exe create kind=group name=parca
.\agent-render.exe create kind=cube name=plaka parent=parca "size=[1.8,0.16,0.7]" bevel=0.045 bevel_segments=6 color=#bd552b metallic=0.55 roughness=0.27
.\agent-render.exe create kind=cylinder name=matkap parent=parca radius=0.12 height=0.4 "position=[-0.6,0,0]"
.\agent-render.exe checkpoint
.\agent-render.exe boolean target=plaka tool=matkap operation=difference keep_tool=true
.\agent-render.exe set target=matkap "position=[0.6,0,0]"
.\agent-render.exe boolean target=plaka tool=matkap
.\agent-render.exe inspect target=plaka
.\agent-render.exe views target=plaka out=plaka-yonler.png
.\agent-render.exe render out=plaka.png
.\agent-render.exe export path=plaka.glb
```

İlk kesimden sonra `keep_tool=true` matkabı olduğu konumda bırakır. Aynı matkap ikinci deliği açınca sahneden çıkar. `restore` komutu, son `checkpoint` anındaki deliksiz plakayı ve matkabı geri getirir. Bellekte tek kontrol noktası tutulur. Kalıcı kopya için `export` kullanın.

## Kesme, birleştirme ve kesişim

`boolean` komutu sonucu `target` nesnesine yazar. Hedefin adı, üst düğümü ve yerel dönüşümü korunur. `tool` ikinci nesnedir.

| `operation` | Sonuç |
|---|---|
| `difference` (varsayılan) | Hedeften ikinci katının hacmini çıkarır. |
| `union` | İki katıyı tek nesnede birleştirir. Birbirine değmeyen parçalar ayrı kabuklar olarak kalır. |
| `intersection` | İki katının ortak hacmini bırakır. |

```powershell
.\agent-render.exe create kind=cylinder name=gobek parent=parca radius=0.2 height=0.3 bevel=0.018 "position=[0,0.12,0]"
.\agent-render.exe boolean target=plaka tool=gobek operation=union
.\agent-render.exe create kind=cube name=sinir "size=[1.5,1,1]"
.\agent-render.exe boolean target=plaka tool=sinir operation=intersection
.\agent-render.exe render out=ortak.png
```

- İşlem, komutla üretilen veya glTF'ten yüklenen kapalı üçgen ağlara uygulanır. Alt düğümler işleme girmez. Üst düğüm dönüşümleri ve aynalanmış ölçekler hesaba katılır.
- İki ayrı nesne seçin. Her kenarı zıt yönlerde kullanan iki üçgen bulunmalı, yüzler dışa bakmalı ve kendi kendine kesişmemelidir. `plane` gibi açık yüzeyler `not_solid` hatası verir. `create kind=mesh` kullanırken çokgen yüzler dışbükey olmalıdır. İçbükey yüzleri önce üçgenlere ayırın.
- Sonuçta hacim kalmazsa `empty_result` döner. Bu durumda iki nesne de korunur. Birleştirme dışındaki işlemlerde kesici ve hedefin gerçekten örtüştüğünü `views` veya `inspect` ile kontrol edin.
- Hedef yüzeylerinin malzemesi korunur. İkinci nesneden gelen yüzler hedefin ilk malzemesini kullanır. Yüz normalleri ve mevcut iki UV kanalı taşınır. Yeni kesit için otomatik doku açılımı yapılmaz.
- `keep_tool=true` kullanırsanız ikinci nesne görünür kalabilir. Gerektiğinde `set target=matkap visible=false` ile gizleyin. Alt düğümleri olan ikinci nesne için `keep_tool=true` gerekir.

## Kenar yuvarlama

`create kind=cube` ve `create kind=cylinder` komutlarında `bevel` yerel yarıçaptır. Sıfır değeri keskin kenar üretir. Kutuda en kısa boyutun yarısından, silindirde hem yarıçaptan hem de yüksekliğin yarısından küçük olmalıdır.

`bevel_segments` değeri 1 ile 32 arasında seçilebilir. 1, düz pah oluşturur. Varsayılan 4'tür. Özellikle yakın çekim için 6–12 makul bir başlangıçtır. Yuvarlama oluşturma sırasında uygulanır. İçe aktarılan ağların veya sonradan açılan deliklerin kenarlarını tek tek yuvarlama desteği yoktur.

## Gruplama ve kopyalama

```powershell
.\agent-render.exe copy target=parca name=ikinci recursive=true "position=[0,0,-1]"
.\agent-render.exe inspect target=ikinci
.\agent-render.exe render out=cift.png
.\agent-render.exe remove target=ikinci recursive=true
.\agent-render.exe stop
$env:AGENT_RENDER_DATA = $oncekiVeriKlasoru
```

- `create kind=group` boş bir üst düğüm oluşturur. `parent` ile eklenen üyeler grubun dönüşümünü izler. `position`, `rotation` ve `scale` üst düğüme göre, `look_at` dünya koordinatlarında verilir.
- `copy` varsayılan olarak tek düğümü aynı üst düğüm altında kopyalar. `recursive=true` ile tüm alt düğümler de kopyalanır. Yinelenen adlar `.001`, `.002` gibi ekler alır. Yeni adları `inspect` ile görebilirsiniz.
- Kopyalar başlangıçta aynı geometriyi ve malzemeyi paylaşır. `boolean` ile yapılan değişiklik yalnızca hedefi etkiler. `set target=...` ile renk değiştirince o kopyanın malzemesi ayrılır. `set material=...` ise belirtilen malzemeyi kullanan bütün nesneleri etkiler.
- `remove` alt düğümleri olan nesneleri yalnızca `recursive=true` ile siler. Malzemeler daha sonra yeniden kullanılabilir.
