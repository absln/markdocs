$ErrorActionPreference = 'Stop'
$root = 'D:\dev\MarkDocs'
$word = New-Object -ComObject Word.Application
$word.Visible = $false
$word.DisplayAlerts = 0
$doc = $word.Documents.Add()
$sel = $word.Selection

$normal = $doc.Styles.Item(-1)
$h1 = $doc.Styles.Item(-2)
$h2 = $doc.Styles.Item(-3)

$sel.Style = $h1
$sel.TypeText("Word 导入演示")
$sel.TypeParagraph()

$sel.Style = $normal
$sel.TypeText("这一段是普通正文，里面")
$sel.Font.Bold = 1
$sel.TypeText("这里加粗")
$sel.Font.Bold = 0
$sel.TypeText("，再")
$sel.Font.Italic = 1
$sel.TypeText("这里斜体")
$sel.Font.Italic = 0
$sel.TypeText("，然后结束。")
$sel.TypeParagraph()

$sel.Style = $h2
$sel.TypeText("一、列表")
$sel.TypeParagraph()
$sel.Style = $normal

$sel.Range.ListFormat.ApplyBulletDefault()
$sel.TypeText("无序项甲")
$sel.TypeParagraph()
$sel.TypeText("无序项乙")
$sel.TypeParagraph()
$sel.Range.ListFormat.RemoveNumbers()

$sel.Range.ListFormat.ApplyNumberDefault()
$sel.TypeText("有序项一")
$sel.TypeParagraph()
$sel.TypeText("有序项二")
$sel.TypeParagraph()
$sel.Range.ListFormat.RemoveNumbers()

$sel.Style = $h2
$sel.TypeText("二、表格")
$sel.TypeParagraph()
$sel.Style = $normal

$tbl = $doc.Tables.Add($sel.Range, 3, 3)
$tbl.Borders.Enable = 1
$tbl.Cell(1, 1).Range.Text = "名字"
$tbl.Cell(1, 2).Range.Text = "类型"
$tbl.Cell(1, 3).Range.Text = "说明"
$tbl.Cell(2, 1).Range.Text = "markdocs-core"
$tbl.Cell(2, 2).Range.Text = "lib"
$tbl.Cell(2, 3).Range.Text = "编辑器内核"
$tbl.Cell(3, 1).Range.Text = "markdocs-app"
$tbl.Cell(3, 2).Range.Text = "bin"
$tbl.Cell(3, 3).Range.Text = "GPUI 视图层"

$sel.EndOf(6) | Out-Null
$sel.TypeParagraph()

$sel.Style = $h2
$sel.TypeText("三、图片")
$sel.TypeParagraph()
$sel.Style = $normal

$img = Join-Path $root 'markdocs-window.png'
if (Test-Path $img) {
    $doc.InlineShapes.AddPicture($img) | Out-Null
}
$sel.EndOf(6) | Out-Null
$sel.TypeParagraph()
$sel.TypeText("最后一段：转换后应当能继续编辑。")

$docx = Join-Path $root 'demo-import.docx'
$pdf = Join-Path $root 'demo-import.pdf'
if (Test-Path $docx) { Remove-Item $docx -Force }
if (Test-Path $pdf) { Remove-Item $pdf -Force }
$doc.SaveAs([string]$docx, 16)
$doc.ExportAsFixedFormat([string]$pdf, 17)
$doc.Close(0)
$word.Quit()
[System.Runtime.InteropServices.Marshal]::ReleaseComObject($sel) | Out-Null
[System.Runtime.InteropServices.Marshal]::ReleaseComObject($doc) | Out-Null
[System.Runtime.InteropServices.Marshal]::ReleaseComObject($word) | Out-Null
Get-ChildItem $docx, $pdf | ForEach-Object { "{0} {1} bytes" -f $_.Name, $_.Length }