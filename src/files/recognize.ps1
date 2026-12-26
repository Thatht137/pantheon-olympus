$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false)
Add-Type -AssemblyName System.Runtime.WindowsRuntime
$null = [Windows.Media.Ocr.OcrEngine, Windows.Foundation, ContentType=WindowsRuntime]
$null = [Windows.Graphics.Imaging.BitmapDecoder, Windows.Foundation, ContentType=WindowsRuntime]
$null = [Windows.Data.Pdf.PdfDocument, Windows.Data.Pdf, ContentType=WindowsRuntime]
$null = [Windows.Storage.Streams.InMemoryRandomAccessStream, Windows.Storage.Streams, ContentType=WindowsRuntime]
$null = [Windows.Globalization.Language, Windows.Globalization, ContentType=WindowsRuntime]
$tasks = [System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
    $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1
}
$asTask = $tasks | Where-Object { $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' } | Select-Object -First 1
$asAction = $tasks | Where-Object { $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncAction' } | Select-Object -First 1
function Read-Operation($op, [Type]$type) {
    $asTask.MakeGenericMethod($type).Invoke($null, @($op)).GetAwaiter().GetResult()
}
$tag = $env:OLYMPUS_OCR_LANGUAGE
if ($tag -eq 'auto') {
    $lang = [Windows.Media.Ocr.OcrEngine]::AvailableRecognizerLanguages | Where-Object LanguageTag -like 'zh-Hans*' | Select-Object -First 1
    if (!$lang) { $lang = [Windows.Media.Ocr.OcrEngine]::AvailableRecognizerLanguages | Select-Object -First 1 }
} else {
    $lang = [Windows.Globalization.Language]::new($tag)
}
if (!$lang) { exit 12 }
$engine = [Windows.Media.Ocr.OcrEngine]::TryCreateFromLanguage($lang)
if (!$engine) { exit 12 }
$max = [Windows.Media.Ocr.OcrEngine]::MaxImageDimension
function Read-Image($inputStream) {
    $inputStream.Seek(0)
    $dec = Read-Operation ([Windows.Graphics.Imaging.BitmapDecoder]::CreateAsync($inputStream)) ([Windows.Graphics.Imaging.BitmapDecoder])
    if ($dec.PixelWidth -gt $max -or $dec.PixelHeight -gt $max) { exit 13 }
    $bitmap = Read-Operation ($dec.GetSoftwareBitmapAsync([Windows.Graphics.Imaging.BitmapPixelFormat]::Bgra8, [Windows.Graphics.Imaging.BitmapAlphaMode]::Ignore)) ([Windows.Graphics.Imaging.SoftwareBitmap])
    try {
        $result = Read-Operation ($engine.RecognizeAsync($bitmap)) ([Windows.Media.Ocr.OcrResult])
        $result.Lines.Text -join [char]10
    } finally { $bitmap.Dispose() }
}
$stream = [Windows.Storage.Streams.InMemoryRandomAccessStream]::new()
$writer = [System.IO.WindowsRuntimeStreamExtensions]::AsStreamForWrite($stream)
[Console]::OpenStandardInput().CopyTo($writer)
$writer.Flush()
$stream.Seek(0)
[Console]::WriteLine($engine.RecognizerLanguage.LanguageTag)
if ($env:OLYMPUS_OCR_PDF -eq '1') {
    $doc = Read-Operation ([Windows.Data.Pdf.PdfDocument]::LoadFromStreamAsync($stream)) ([Windows.Data.Pdf.PdfDocument])
    if ($doc.PageCount -gt 32) { exit 14 }
    for ($i=0; $i -lt $doc.PageCount; $i++) {
        $page = $doc.GetPage($i)
        $img = [Windows.Storage.Streams.InMemoryRandomAccessStream]::new()
        try {
            $options = [Windows.Data.Pdf.PdfPageRenderOptions]::new()
            $scale = [Math]::Min(2.5, [Math]::Min(3200, $max) / [Math]::Max($page.Size.Width, $page.Size.Height))
            $options.DestinationWidth = [Math]::Max(1,[int]($page.Size.Width * $scale))
            $options.DestinationHeight = [Math]::Max(1,[int]($page.Size.Height * $scale))
            $null = $asAction.Invoke($null,@($page.RenderToStreamAsync($img,$options))).GetAwaiter().GetResult()
            if ($i) { [Console]::Write([char]12) }
            [Console]::Write([string](Read-Image $img))
        } finally { $page.Dispose(); $img.Dispose() }
    }
} else {
    [Console]::Write([string](Read-Image $stream))
}
$writer.Dispose()
