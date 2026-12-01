# Compila o B_Attomic Desk e instala para o seu usuário (sem precisar de administrador):
#   - executável em %LOCALAPPDATA%\Programs\B_Attomic Desk\battomic-desk.exe
#   - atalhos na Área de Trabalho e no Menu Iniciar, com o ícone do átomo
#
# Uso (na pasta do repositório):  powershell -ExecutionPolicy Bypass -File scripts\instalar.ps1
# Rode de novo para atualizar. Feche o app antes, senão o executável fica em uso.

$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$cargo = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe'
if (-not (Test-Path $cargo)) { $cargo = 'cargo' }

Write-Host 'Compilando a versão de release...'
& $cargo build --release --manifest-path (Join-Path $repo 'Cargo.toml')
if ($LASTEXITCODE -ne 0) { throw 'A compilação falhou.' }

$name = 'B_Attomic Desk'
$dest = Join-Path $env:LOCALAPPDATA "Programs\$name"
New-Item -ItemType Directory -Force -Path $dest | Out-Null

$exe = Join-Path $dest 'battomic-desk.exe'
if (Get-Process -Name 'battomic-desk' -ErrorAction SilentlyContinue) {
    throw 'O B_Attomic Desk está aberto. Feche-o e rode o script de novo.'
}
Copy-Item (Join-Path $repo 'target\release\battomic-desk.exe') $exe -Force

$ico = Join-Path $dest 'battomic-desk.ico'
& $exe --write-icon $ico
if ($LASTEXITCODE -ne 0) { throw 'Não foi possível gravar o ícone.' }

$shell = New-Object -ComObject WScript.Shell
$places = @(
    [Environment]::GetFolderPath('Desktop'),
    (Join-Path ([Environment]::GetFolderPath('Programs')) '')
)
foreach ($dir in $places) {
    $link = $shell.CreateShortcut((Join-Path $dir "$name.lnk"))
    $link.TargetPath = $exe
    $link.WorkingDirectory = $dest
    $link.IconLocation = "$ico,0"
    $link.Description = 'Terminais SSH e sessões do Claude Code para as suas VPS'
    $link.Save()
}

Write-Host "Pronto: $exe"
Write-Host 'Atalhos criados na Área de Trabalho e no Menu Iniciar.'
