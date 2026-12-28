# CLI ve MCP ile çalışma

Komutları paketin açıldığı klasörde PowerShell ile çalıştırın. `--version` sürümü verir. `help` komutların alanlarını listeler. `schema` tüm komutların, `schema batch` yalnız toplu çağrının girdi şemasını JSON olarak verir. Bu üç komut arka plan süreci açmaz. `doctor` Cycles'ı başlatır ve kullanılabilen aygıtı denetler.

## Bir sahneyi tek çağrıda kurma

Örneği `kupa.json` adlı bir UTF-8 dosyasına kaydedin. Birim metre, yukarı eksen Y'dir. Örnek, yuvarlatılmış bir gövdeden silindir çıkarıp bir kap oluşturur.

```json
{
  "steps": [
    {"command":"create","args":{"kind":"cylinder","name":"govde","radius":0.5,"height":1,"bevel":0.035,"color":"#376577"}},
    {"command":"create","args":{"kind":"cylinder","name":"ic","radius":0.42,"height":1,"position":[0,0.1,0]}},
    {"command":"boolean","args":{"target":"govde","tool":"ic","operation":"difference"}},
    {"command":"create","args":{"kind":"camera","position":[1.6,1.65,2.2],"look_at":[0,0,0],"fov":30}},
    {"command":"render","args":{"out":"kupa.png","width":640,"height":640}}
  ]
}
```

Her yeni çalışma için ayrı bir oturum adı seçin. Aşağıdaki komutlar örneği çalıştırır, rengi değiştirir, iki görüntünün farkını kaydeder ve önceki rengi geri getirir.

```powershell
$env:AGENT_RENDER_SESSION = 'kupa-01'
.\agent-render.exe batch '@kupa.json'
.\agent-render.exe checkpoint
.\agent-render.exe set target=govde color=#bf7149
.\agent-render.exe render out=kupa-2.png width=640 height=640
.\agent-render.exe diff out=fark.png
.\agent-render.exe restore
.\agent-render.exe export path=kupa.glb
.\agent-render.exe stop
```

Komut satırında `key=value`, `'@dosya.json'` veya `-` ile standart girdiden tek JSON nesnesi verebilirsiniz. Göreli yollar komutu çalıştırdığınız klasöre göre çözülür. Örnek dosyanın bulunduğu klasör ve çalışma klasörü farklıysa çıktı çalışma klasörüne kaydedilir.

```powershell
'{"steps":[{"command":"status"},{"command":"inspect","args":{"limit":3}}]}' | .\agent-render.exe batch -
```

Bir `batch` içinde 1–512 adım sırayla çalışır. Her birinin `command` alanı zorunludur. Parametreleri `args` içinde verin. `batch`, `checkpoint`, `restore` ve `stop` adım olamaz. Hata olursa işlem durur ve varsayılan olarak önceki sahne geri yüklenir. Diskte zaten oluşturulmuş veya üzerine yazılmış dosyalar geri alınmaz. `"rollback": false` seçerseniz hatadan önce tamamlanan adımların değişiklikleri sahnede kalır.

## Oturum ve dosya ömrü

| Ortam değişkeni | Etkisi |
|---|---|
| `AGENT_RENDER_DATA` | Varsayılan veri kökü programın yanındaki `data` klasörüdür. Birden çok istemci aynı sahneye erişecekse tümünde aynı mutlak yolu kullanın. |
| `AGENT_RENDER_SESSION` | İsteğe bağlı, 1–64 ASCII harf, rakam, `-` veya `_`. Harf büyüklüğü önemli değildir. Örneğin `kupa-01` için klasör `data\sessions\session-kupa-01` olur. |
| `AGENT_RENDER_IDLE_SECONDS` | Sürecin boşta kapanma süresi. Varsayılan 600 saniye. Süreç başlarken okunur. |
| `AGENT_RENDER_TIMEOUT_SECONDS` | İstemcinin sırada bekleme ve yanıt bekleme sürelerini ayrı ayrı sınırlar. Varsayılanlar sırasıyla 1 saat ve 24 saattir. |

Süreleri 1 ile 86400 arasında tam sayı olarak saniye cinsinden verin. İstemcinin beklemeyi bırakması GPU'daki işi iptal etmez. `daemon_timeout` alırsanız yeni komut göndermeden önce `status` ile durumu denetleyin. Aynı komutu otomatik tekrarlamak sahneyi ikinci kez değiştirebilir.

Aynı Windows hesabı ve aynı veri klasöründeki çağrılar bir arka plan sürecini paylaşır. Farklı oturumlar ayrı sahne, günlük, önbellek, `settings.json` ve varsayılan çıktı dosyaları kullanır. Her açık sahne bellekte yer kaplar. İki oturumda aynı `out` yolunu seçerseniz son yazılan dosya geçerli olur.

`checkpoint` bellekte bir sahne tutar. Yeni kayıt öncekinin yerini alır. `reset confirm=true` sahneyi ve render geçmişini temizler, kayıtlı noktayı korur. `restore` o sahneyi yükler ve render geçmişini sıfırlar. `stop` ve boşta kapanma hem sahneyi hem kayıtlı noktayı siler. Sonraki oturuma aktarmak için önce `export` kullanın.

## MCP istemcileri

MCP sunucusu `agent-render.exe mcp` ile başlatılır. İstemciye ayrı bir oturum adı verin. Codex için örnek ayar aşağıdadır. Dosya yolunu kendi paketinize göre değiştirin.

```toml
[mcp_servers.agent-render]
command = 'C:\agent-render\agent-render.exe'
args = ["mcp"]
tool_timeout_sec = 300
env = { AGENT_RENDER_SESSION = "tasarim" }
```

MCP'de `batch` aracının argümanı yukarıdaki JSON nesnesidir. Göreli yollar sunucunun çalışma klasörüne bağlı olduğundan oturumlar arasında dosya paylaşırken mutlak yol verin. MCP araçları sahne dışında yerel dosya da yazabilir. Yalnız güvendiğiniz istemcilerden başlatın.

Başarılı ve başarısız araç yanıtlarında ilk metin bloğu tek JSON nesnesi taşır. Aynı bilgi `structuredContent` içinde de bulunur. `render`, `views`, `diff` ve son adımı bunlardan biri olan `batch` PNG'yi ekler. Görüntü istemiyorsanız en üst düzeyde `"show": false` verin. PNG 4 MiB sınırını aşarsa dosya diskte kalır ve yanıtta `preview_omitted` uyarısı görünür. `stop` yalnız CLI'de bulunur.

CLI işlem çıkış kodu başarıda 0, hatada 1'dir. Önce `ok` alanını, ardından `result` ve `warnings` veya `error.code` ve `error.message` alanlarını okuyun. Başlangıçta `engine_missing` alırsanız ZIP'i tüm DLL ve `lib` dosyalarıyla birlikte yeniden açın. Arka plan süreci beklenmedik biçimde kapanırsa oturum klasöründeki `daemon.log` dosyasını inceleyin.
