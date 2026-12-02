param(
    [Parameter(Mandatory = $true)][string] $Exe,
    [string] $Samples = (Join-Path $PSScriptRoot '..\验收样本'),
    [string] $Report = (Join-Path $PWD '页间-Windows验收.json'),
    [switch] $OfficeOnly,
    [switch] $WindowOnly
)
$ErrorActionPreference = 'Stop'
$Exe = (Resolve-Path -LiteralPath $Exe).Path
$Samples = (Resolve-Path -LiteralPath $Samples).Path
$Report = [IO.Path]::GetFullPath($Report)
$Utf8 = New-Object Text.UTF8Encoding($false)
$Scratch = Join-Path ([IO.Path]::GetTempPath()) ('Quireloft-QA-' + [Guid]::NewGuid().ToString('N'))
[IO.Directory]::CreateDirectory($Scratch) | Out-Null
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class QuireloftTestDialog {
    private delegate bool WindowCallback(IntPtr window, IntPtr state);
    [DllImport("user32.dll")] private static extern bool EnumWindows(WindowCallback callback, IntPtr state);
    [DllImport("user32.dll")] private static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] private static extern int GetWindowText(IntPtr window, StringBuilder text, int length);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] private static extern int GetClassName(IntPtr window, StringBuilder text, int length);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] public static extern bool IsZoomed(IntPtr window);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr window);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr window, int command);
    [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(IntPtr window, out int process);
    public static IntPtr Find(bool save, int app) {
        IntPtr found=IntPtr.Zero;
        EnumWindows(delegate(IntPtr window, IntPtr state) {
            if (!IsWindowVisible(window)) return true;
            var cls=new StringBuilder(160); GetClassName(window,cls,cls.Capacity);
            if (cls.ToString()!="#32770") return true;
            var title=new StringBuilder(200); GetWindowText(window,title,title.Capacity);
            string name=title.ToString(); int pid; GetWindowThreadProcessId(window,out pid);
            bool named=save ? (name.Contains("存") || name.IndexOf("Save",StringComparison.OrdinalIgnoreCase)>=0)
                            : (name.Contains("打开") || name.IndexOf("Open",StringComparison.OrdinalIgnoreCase)>=0);
            if (named || (pid==app && name.Length==0)) {found=window;return false;}
            return true;
        },IntPtr.Zero);
        return found;
    }
}
'@
$Result = [ordered]@{ os = [Environment]::OSVersion.VersionString; executable = $Exe; checks = @(); timingsMs = [ordered]@{}; memory = [ordered]@{} }
$Machine = Get-CimInstance Win32_ComputerSystem
$Result.hardware = @{ logicalCPUs = $Machine.NumberOfLogicalProcessors; ramMiB = [math]::Round($Machine.TotalPhysicalMemory/1MB) }
$Running = @(Get-Process -Name ([IO.Path]::GetFileNameWithoutExtension($Exe)) -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $Exe })
if ($Running.Count) { throw '请先关闭这份发布程序，再运行独立验收。' }
$RegistryRoots = @('HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients','HKLM:\SOFTWARE\Microsoft\EdgeUpdate\Clients','HKCU:\SOFTWARE\Microsoft\EdgeUpdate\Clients')
$Result.webView2 = @($RegistryRoots | ForEach-Object { Get-ChildItem -Path $_ -ErrorAction SilentlyContinue } | ForEach-Object { Get-ItemProperty $_.PSPath } | Where-Object { $_.name -like '*WebView2*' } | Select-Object -ExpandProperty pv -Unique) -join ', '
$PortFinder = New-Object Net.Sockets.TcpListener([Net.IPAddress]::Loopback,0)
$PortFinder.Start(); $DebugPort = $PortFinder.LocalEndpoint.Port; $PortFinder.Stop()
$PreviousArguments = $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
$PreviousUserData = $env:WEBVIEW2_USER_DATA_FOLDER
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=$DebugPort"
$env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $Scratch 'webview'
$script:CdpId = 0
$script:Cdp = $null
$App = $null
$Shell = New-Object -ComObject WScript.Shell

function Check([bool] $Value, [string] $Message) {
    if (-not $Value) { throw $Message }
    $Result.checks += $Message
    Write-Output $Message | Out-Host
}
function Call-Cdp([string] $Method, [hashtable] $Parameters = @{}) {
    $script:CdpId++
    $id = $script:CdpId
    $json = @{ id=$id; method=$Method; params=$Parameters } | ConvertTo-Json -Depth 12 -Compress
    $out = [ArraySegment[byte]]::new($Utf8.GetBytes($json))
    $timeout = [Threading.CancellationTokenSource]::new(30000)
    try {
        $script:Cdp.SendAsync($out,[Net.WebSockets.WebSocketMessageType]::Text,$true,$timeout.Token).GetAwaiter().GetResult() | Out-Null
        do {
            $stream = New-Object IO.MemoryStream
            try {
                do {
                    $buffer = [byte[]]::new(65536)
                    $read = $script:Cdp.ReceiveAsync([ArraySegment[byte]]::new($buffer),$timeout.Token).GetAwaiter().GetResult()
                    if ($read.MessageType -eq [Net.WebSockets.WebSocketMessageType]::Close) { throw 'WebView2 调试连接已关闭' }
                    $stream.Write($buffer,0,$read.Count)
                } until ($read.EndOfMessage)
                $message = $Utf8.GetString($stream.ToArray()) | ConvertFrom-Json
            } finally { $stream.Dispose() }
        } until ($message.id -eq $id)
        if ($message.error) { throw $message.error.message }
        return $message.result
    } finally { $timeout.Dispose() }
}
function Js([string] $Expression) {
    $result = Call-Cdp 'Runtime.evaluate' @{ expression=$Expression; returnByValue=$true; awaitPromise=$true; userGesture=$true }
    if ($result.exceptionDetails) { throw ("WebView2: " + $result.exceptionDetails.exception.description) }
    return $result.result.value
}
function Literal([string] $Value) { return (ConvertTo-Json -InputObject $Value -Compress) }
function Wait-Ui([string] $Expression, [int] $Seconds = 45) {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    do { if (Js $Expression) { return }; Start-Sleep -Milliseconds 60 } while ($watch.Elapsed.TotalSeconds -lt $Seconds)
    throw ("窗口等待超时: " + $Expression + ' / ' + (Js 'document.title+" / "+document.querySelector("#status")?.textContent'))
}
function Start-AppFile([string] $Path) {
    Start-Process -FilePath $Exe -ArgumentList ('"'+$Path+'"') | Out-Null
}
function Open-AppFile([string] $Path, [string] $Selector) {
    $watch = [Diagnostics.Stopwatch]::StartNew();Start-AppFile $Path
    $name = Literal ([IO.Path]::GetFileName($Path)); $selectorText = Literal $Selector
    Wait-Ui "document.getElementById('title').textContent===$name && !!document.querySelector('.pane:not([hidden])')?.querySelector($selectorText)"
    Js 'new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(()=>r(true))))' | Out-Null
    return [math]::Round($watch.Elapsed.TotalMilliseconds,1)
}
function Close-Current {
    $tab = Js 'document.querySelector(".tab-holder.active .tab").id'
    Js 'document.querySelector(".tab-holder.active .close-tab").click()' | Out-Null
    Wait-Ui ("!document.getElementById("+(Literal $tab)+")")
}
function Write-Lines([string] $Path,[int64] $Bytes,[int] $Rows,[string] $Prefix) {
    $stream = [IO.File]::Create($Path)
    try {
        $length = [math]::Floor($Bytes/$Rows); $extra = $Bytes % $Rows
        for ($pass=0;$pass -lt 2;$pass++) {
            $count = if ($pass -eq 0) { $extra } else { $Rows-$extra }
            $width = if ($pass -eq 0) { $length+1 } else { $length }
            $line = $Prefix.PadRight([int]$width-2) + "`r`n"
            $chunk = [Text.Encoding]::ASCII.GetBytes($line * 4096)
            for ($n=0;$n -lt $count;$n+=4096) { $stream.Write($chunk,0,[int]([math]::Min($count-$n,4096)*$width)) }
        }
    } finally { $stream.Dispose() }
}
function App-Memory {
    $all = @(Get-CimInstance Win32_Process -Property ProcessId,ParentProcessId,WorkingSetSize,PeakWorkingSetSize)
    $ids = @($App.Id)
    do { $next = @($all | Where-Object { $ids -contains [int]$_.ParentProcessId -and $ids -notcontains [int]$_.ProcessId } | ForEach-Object { [int]$_.ProcessId }); $ids += $next } while ($next.Count)
    $procs = @($all | Where-Object { $ids -contains [int]$_.ProcessId })
    return @{ processes=$procs.Count; workingSetMiB=[math]::Round(($procs | Measure-Object WorkingSetSize -Sum).Sum/1MB,1) }
}
function Switch-ToMarkdown {
    return Js @'
(async()=>{
    const time=performance.now()
    Array.from(document.querySelectorAll('[role=tab]')).find(t=>t.textContent==='随笔.md').click()
    await new Promise(requestAnimationFrame)
    if (!document.activeElement.closest('.cm-content')) throw Error('Markdown 未恢复输入焦点')
    document.execCommand('insertText',false,'验')
    await new Promise(requestAnimationFrame)
    return Math.round((performance.now()-time)*10)/10
})()
'@
}
function Choose-DialogPath([string] $Path, [bool] $Saving = $false) {
    $watch=[Diagnostics.Stopwatch]::StartNew()
    do {
        $dialog=[QuireloftTestDialog]::Find($Saving,$App.Id)
        if ($dialog -ne [IntPtr]::Zero) { break }
        Start-Sleep -Milliseconds 90
    } while ($watch.Elapsed.TotalSeconds -lt 45)
    if ($dialog -eq [IntPtr]::Zero) { throw 'Windows 文件对话框没有出现' }
    [QuireloftTestDialog]::SetForegroundWindow($dialog) | Out-Null
    Start-Sleep -Milliseconds 350
    $Shell.SendKeys('%n'); Start-Sleep -Milliseconds 200
    $Shell.SendKeys('^a'); Start-Sleep -Milliseconds 120
    # The native dialog already starts in the source folder for Save As.
    $entry=if ($Saving) { [IO.Path]::GetFileName($Path) } else { $Path }
    [Windows.Forms.Clipboard]::SetText($entry)
    $Shell.SendKeys('^v'); Start-Sleep -Milliseconds 250; $Shell.SendKeys('{ENTER}')

}
try {
    $txt=Join-Path $Scratch 'cold.txt'; $code=Join-Path $Scratch 'highlight.cpp'; $log=Join-Path $Scratch 'million.log'; $csv=Join-Path $Scratch 'million.csv'
    if ($OfficeOnly -or $WindowOnly) { [IO.File]::WriteAllText($txt,'页间 Windows 验收',$Utf8) }
    else {
    Write-Lines $txt 1MB 16384 'FIRST text';Write-Lines $code 10MB 81920 'int value = 42; //';Write-Lines $log 100MB 1000000 'INFO log record';Write-Lines $csv 100MB 1000000 '00123,"garden,notes",sample'
    }
    $cold=[Diagnostics.Stopwatch]::StartNew(); $App=Start-Process -FilePath $Exe -ArgumentList ('"'+$txt+'"') -PassThru
    $wc=New-Object Net.WebClient
    try {
        $wc.Proxy=$null
        do {
            $target=$null
            try { $target=(ConvertFrom-Json -InputObject $wc.DownloadString("http://127.0.0.1:$DebugPort/json/list")) | Where-Object { $_.type -eq 'page' -and $_.url -like '*tauri.localhost*' } | Select-Object -First 1 } catch {}
            if (-not $target) { Start-Sleep -Milliseconds 50 }
        } until ($target -or $cold.Elapsed.TotalSeconds -gt 180 -or $App.HasExited)
    } finally { $wc.Dispose() }
    if (-not $target) { throw '发布程序未提供可连接的 WebView2 窗口。请核对系统运行库。' }
    $script:Cdp = New-Object Net.WebSockets.ClientWebSocket
    $script:Cdp.Options.Proxy = $null
    $script:Cdp.ConnectAsync([Uri]$target.webSocketDebuggerUrl,[Threading.CancellationToken]::None).GetAwaiter().GetResult() | Out-Null
    $engineInfo=Call-Cdp 'Browser.getVersion'
    $Result.webViewEngine=$engineInfo.product
    Wait-Ui 'document.getElementById("title")?.textContent==="cold.txt" && document.querySelector(".pane:not([hidden]) .cm-content[contenteditable=true]")!==null'
    Js 'new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(()=>r(true))))' | Out-Null
    $Result.timingsMs.coldProcessToEditableUpperBound=[math]::Round($cold.Elapsed.TotalMilliseconds,1)
    Check (Js 'document.activeElement.closest(".cm-content")!==null') '从 Windows 文件路径启动并恢复输入焦点'
    Close-Current
    Js 'document.getElementById("sample-note").click()' | Out-Null
    if ($WindowOnly) {
        Close-Current
        Wait-Ui '!document.querySelector("[role=tab]") && !document.getElementById("empty-state").hidden'
        Check (Js 'document.getElementById("save").disabled && document.getElementById("save-as").disabled') '关闭最后一页后可从空工作区打开文件'
        Wait-Ui '!document.getElementById("window-controls").hidden'
        $App.Refresh()
        $windowHandle=$App.MainWindowHandle
        Js 'document.getElementById("maximize").click()' | Out-Null
        Wait-Ui 'document.getElementById("maximize").title==="还原窗口"'
        Check ([QuireloftTestDialog]::IsZoomed($windowHandle)) '顶栏按钮最大化 Windows 窗口'
        Js 'document.getElementById("maximize").click()' | Out-Null
        Wait-Ui 'document.getElementById("maximize").title==="最大化窗口"'
        Check (-not [QuireloftTestDialog]::IsZoomed($windowHandle)) '顶栏按钮还原 Windows 窗口'
        Js 'document.getElementById("minimize").click()' | Out-Null
        $minimizeWait=[Diagnostics.Stopwatch]::StartNew()
        while (-not [QuireloftTestDialog]::IsIconic($windowHandle) -and $minimizeWait.Elapsed.TotalSeconds -lt 5) { Start-Sleep -Milliseconds 50 }
        Check ([QuireloftTestDialog]::IsIconic($windowHandle)) '顶栏按钮最小化 Windows 窗口'
        [void][QuireloftTestDialog]::ShowWindow($windowHandle,9)
        [void](Open-AppFile (Join-Path $Samples '图文笔记.pdf') '.pdf-page:not([hidden])')
        Js 'document.querySelector(".pdf-pane .word-nav button:last-of-type").click()' | Out-Null
        Wait-Ui 'document.querySelector(".pdf-pane .page-field").value==="2" && !!document.querySelector(".pdf-surface[data-page=\"2\"] .pdf-page:not([hidden])")'
        Check (Js 'document.querySelector(".pdf-page").width>0 && document.getElementById("save").disabled') '在 Windows 标签页中打开本地 PDF 并翻页'
        Js 'setTimeout(()=>document.getElementById("close-window").click(),100);true' | Out-Null
        Check ($App.WaitForExit(10000)) '顶栏关闭 Windows 窗口'
        $Result.success=$true
        return
    }
    if (-not $OfficeOnly) {
    $Result.timingsMs.warmProcessToText=Open-AppFile $txt '.cm-content[contenteditable=true]'
    $Result.timingsMs.codeOpen=Open-AppFile $code '.cm-line span'
    Js 'window.qaKeys=[]; document.addEventListener("keydown",e=>{if(e.key==="x"){let t=performance.now();requestAnimationFrame(()=>requestAnimationFrame(()=>window.qaKeys.push(performance.now()-t))) }},true)' | Out-Null
    for($i=0;$i -lt 65;$i++) {
        Call-Cdp 'Input.dispatchKeyEvent' @{type='keyDown';key='x';code='KeyX';text='x';windowsVirtualKeyCode=88} | Out-Null
        Call-Cdp 'Input.dispatchKeyEvent' @{type='keyUp';key='x';code='KeyX';windowsVirtualKeyCode=88} | Out-Null
        Wait-Ui ('window.qaKeys.length>='+($i+1))
    }
    $Result.timingsMs.codeKeyP95=Js 'window.qaKeys.sort((a,b)=>a-b)[Math.ceil(window.qaKeys.length*.95)-1]'
    Check (Js 'document.querySelector(".pane:not([hidden]) .cm-content").innerText.includes("x".repeat(65))') '10 MiB C++ 始终开启高亮并接收 65 次按键'
    foreach($p in @($log,$csv)) {
        $kind=[IO.Path]::GetExtension($p).TrimStart('.')
        $Result.timingsMs["${kind}100MiB"]=Open-AppFile $p '.cm-content'
        Check (Js '(()=>{const s=document.querySelector(".pane:not([hidden]) .cm-scroller");s.scrollTop=180;return s.scrollTop>0})()') "100 MiB $kind 首屏可滚动"
        Wait-Ui '!document.getElementById("save").disabled' 150
        Close-Current
    }
    
    $round=Join-Path $Scratch 'roundtrip.txt'; $copy=Join-Path $Scratch 'copy.txt'
    $full=[Text.UTF8Encoding]::new($true);[IO.File]::WriteAllText($round,"原文`r`n尾行`r`n",$full)
    $Shell.AppActivate($App.Id) | Out-Null
    Js 'document.getElementById("open").click()' | Out-Null;Start-Sleep -Milliseconds 900;Choose-DialogPath $round
    Wait-Ui 'document.getElementById("title").textContent==="roundtrip.txt" && !!document.querySelector(".pane:not([hidden]) .cm-content")'
    Call-Cdp 'Input.insertText' @{text='中文修改'} | Out-Null
    Call-Cdp 'Input.dispatchKeyEvent' @{type='keyDown';key='z';code='KeyZ';modifiers=2;windowsVirtualKeyCode=90} | Out-Null
    Call-Cdp 'Input.dispatchKeyEvent' @{type='keyUp';key='z';code='KeyZ';modifiers=2;windowsVirtualKeyCode=90} | Out-Null
    Wait-Ui '!document.querySelector(".pane:not([hidden]) .cm-content").innerText.includes("中文修改")'
    Call-Cdp 'Input.imeSetComposition' @{text='中文修改';selectionStart=4;selectionEnd=4} | Out-Null
    Call-Cdp 'Input.insertText' @{text='中文修改'} | Out-Null
    Wait-Ui 'document.querySelector(".pane:not([hidden]) .cm-content").innerText.includes("中文修改")'
    Js 'document.getElementById("save-as").click()' | Out-Null;Start-Sleep -Milliseconds 800;Choose-DialogPath $copy $true
    Wait-Ui 'document.getElementById("title").textContent==="copy.txt" && !document.getElementById("save").disabled'
    $expected=[byte[]]($full.GetPreamble()+$full.GetBytes("中文修改原文`r`n尾行`r`n"))
    Check ([Convert]::ToBase64String($expected) -eq [Convert]::ToBase64String([IO.File]::ReadAllBytes($copy))) '系统打开/另存、中文组合输入、撤销及 BOM/CRLF 全字节一致'
    Close-Current;[void](Open-AppFile $copy '.cm-content');Check (Js 'document.querySelector(".pane:not([hidden]) .cm-content").innerText.includes("中文修改原文")') '新文件可由 Windows 重新打开'
    Call-Cdp 'Input.insertText' @{text='暂存'} | Out-Null
    Wait-Ui 'document.querySelector(".tab-holder.active").classList.contains("changed")'
    Js 'document.querySelector(".tab-holder.active .close-tab").click()' | Out-Null
    Start-Sleep -Milliseconds 650;$Shell.SendKeys('{ESC}');Start-Sleep -Milliseconds 200
    Check (Js 'document.getElementById("title").textContent==="copy.txt" && document.querySelector(".pane:not([hidden]) .cm-content").innerText.includes("暂存")') '取消放弃修改后，原标签和内容仍在'
    [IO.File]::WriteAllText($copy,"磁盘上另一个程序的版本",$full)
    Js 'document.getElementById("save").click()' | Out-Null
    Wait-Ui 'document.getElementById("status").textContent.includes("磁盘上的文件已经改变")'
    Check ([IO.File]::ReadAllText($copy) -eq '磁盘上另一个程序的版本') '外部改动的文件不会被当前标签覆盖'
    }
    $Result.memory.beforeOffice=App-Memory
    $word=Join-Path $Scratch 'edited.docx';Copy-Item -LiteralPath (Join-Path $Samples '图文笔记.docx') -Destination $word
    (Get-Item -LiteralPath $word).IsReadOnly=$false
    $Result.timingsMs.wordView=Open-AppFile $word '.word-paper .word-run'
    Js 'document.getElementById("edit").click(); const qaRun=[...document.querySelectorAll(".pane:not([hidden]) .word-run")].find(n=>n.textContent==="春天的记录"); qaRun.focus();const r=new Range();r.selectNodeContents(qaRun);let sel=getSelection();sel.removeAllRanges();sel.addRange(r)' | Out-Null
    Call-Cdp 'Input.insertText' @{text='冬天的记录'} | Out-Null
    Js 'document.getElementById("save").click()' | Out-Null;Wait-Ui 'document.getElementById("status").textContent==="已保存"'
    $Result.memory.wordOpen=App-Memory
    Close-Current;[void](Open-AppFile $word '.word-paper');Check (Js 'document.querySelector(".pane:not([hidden]) .word-paper").innerText.includes("冬天的记录")') 'Windows 原生 Rust 编辑并重开 DOCX'
    $book=Join-Path $Scratch 'edited.xlsx';Copy-Item -LiteralPath (Join-Path $Samples '物资清单.xlsx') -Destination $book
    (Get-Item -LiteralPath $book).IsReadOnly=$false
    $Result.timingsMs.excelView=Open-AppFile $book '.sheet-grid td'
    Js 'document.getElementById("edit").click();document.querySelector(".pane:not([hidden]) td[data-row=\"3\"][data-col=\"2\"]").click()' | Out-Null
    Wait-Ui 'document.querySelector(".pane:not([hidden]) .cell-input").value==="2"'
    Js 'const a=document.querySelector(".pane:not([hidden]) .cell-input");a.value="7";a.dispatchEvent(new Event("input",{bubbles:true}));document.getElementById("save").click()' | Out-Null
    Wait-Ui 'document.getElementById("status").textContent==="已保存"'
    Close-Current;[void](Open-AppFile $book '.sheet-grid td')
    Js '[...document.querySelectorAll(".pane:not([hidden]) .sheet-tabs button")].find(b=>b.textContent==="汇总").click()' | Out-Null
    Wait-Ui 'document.querySelector(".pane:not([hidden]) td[data-row=\"1\"][data-col=\"2\"]")?.textContent==="20"'
    Check $true 'Windows 原生 Rust 编辑并重开 XLSX，跨表结果为 20'
    $Result.memory.wordAndExcelOpen=App-Memory
    Js '[...document.querySelectorAll("[role=tab]")].find(n=>n.textContent==="随笔.md").click();document.getElementById("edit").click()' | Out-Null
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $largeBook=Join-Path $Scratch 'background.docx'
    Copy-Item -LiteralPath (Join-Path $Samples '图文笔记.docx') -Destination $largeBook
    $zip=[IO.Compression.ZipFile]::Open($largeBook,[IO.Compression.ZipArchiveMode]::Update)
    try {
        $zip.GetEntry('word/document.xml').Delete()
        $entry=$zip.CreateEntry('word/document.xml')
        $writer=[IO.StreamWriter]::new($entry.Open(),$Utf8)
        try {
            $writer.Write('<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>')
            $writer.Write('<w:p><w:r><w:t>后台文档的中文段落。</w:t></w:r></w:p>'*6000)
            $writer.Write('<w:sectPr/></w:body></w:document>')
        } finally { $writer.Dispose() }
    } finally { $zip.Dispose() }
    Start-AppFile $largeBook
    Wait-Ui 'document.getElementById("title").textContent==="background.docx"'
    $Result.backgroundLoadPending=Js 'document.getElementById("save").disabled'
    $Result.timingsMs.officeLoadSwitchAndInput=Switch-ToMarkdown
    Js '[...document.querySelectorAll("[role=tab]")].find(n=>n.textContent==="background.docx").click()' | Out-Null
    Wait-Ui '!document.getElementById("save").disabled && !!document.querySelector(".pane:not([hidden]) .word-run")' 180
    Js 'document.getElementById("edit").click();document.querySelector(".pane:not([hidden]) .word-run").focus()' | Out-Null
    Call-Cdp 'Input.insertText' @{text='后台保存'} | Out-Null
    Js 'document.getElementById("save").click()' | Out-Null
    $Result.backgroundSavePending=Js 'document.getElementById("save").disabled'
    $Result.timingsMs.officeSaveSwitchAndInput=Switch-ToMarkdown
    Wait-Ui '![...document.querySelectorAll(".tab-holder")].find(n=>n.querySelector(".tab-caption").textContent==="background.docx").classList.contains("changed")' 90
    $Result.memory.withBackgroundOffice=App-Memory
    $Result.success=$true
} catch {
    $Result.success=$false; $Result.error=$_.Exception.Message
    throw
} finally {
    if ($script:Cdp) { $script:Cdp.Dispose() }
    if ($App -and !$App.HasExited) { $App.Kill();$App.WaitForExit(10000) | Out-Null }
    $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = $PreviousArguments
    $env:WEBVIEW2_USER_DATA_FOLDER = $PreviousUserData
    [IO.File]::WriteAllText($Report,($Result | ConvertTo-Json -Depth 10),$Utf8)
    Start-Sleep -Milliseconds 350
    Remove-Item -LiteralPath $Scratch -Recurse -Force -ErrorAction SilentlyContinue
    Write-Output $Report
}
