$m="C:\Program Files\Microsoft Visual Studio\18\Community\VC\Tools\MSVC\14.44.35207"; $k="C:\Program Files (x86)\Windows Kits\10"; $v="10.0.22621.0"
$env:INCLUDE="$m\include;$k\Include\$v\ucrt;$k\Include\$v\um;$k\Include\$v\shared;$k\Include\$v\winrt"
$env:LIB="$m\lib\x64;$k\Lib\$v\ucrt\x64;$k\Lib\$v\um\x64"
$env:PATH="$m\bin\HostX64\x64;$k\bin\$v\x64;$env:PATH"
Set-Location C:\src\Cloudroom
cargo @args 2>&1
