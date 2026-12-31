# SPDX-License-Identifier: GPL-3.0-or-later
# Gives a Windows machine without a graphics card Vulkan on the processor: Mesa's lavapipe and the Vulkan loader.
# For GitHub's build machines. It writes to the system's list of drivers, so don't run it on your own PC.
$ErrorActionPreference = "Stop"
if (-not $env:GITHUB_ACTIONS) { throw "this is for GitHub's build machines (see CLAUDE.md)" }

$to = "$env:RUNNER_TEMP\software-vulkan"
New-Item -ItemType Directory -Force $to | Out-Null

function Get-Part($name, $url, $sha256, $keep) {
    $file = "$to\$name"
    curl.exe -sSLf --retry 5 --retry-all-errors -o $file $url
    if ($LASTEXITCODE) { throw "could not download $url" }
    $got = (Get-FileHash $file -Algorithm SHA256).Hash
    if ($got -ne $sha256) { throw "$name is not the file we know: $got" }
    7z e $file "-o$to" -y $keep | Out-Null
    if ($LASTEXITCODE) { throw "could not unpack $name" }
}

# Mesa (MIT), built by github.com/pal1000/mesa-dist-win
Get-Part "mesa.7z" "https://github.com/pal1000/mesa-dist-win/releases/download/26.3.1/mesa3d-26.3.1-release-msvc.7z" `
    "64e84cf13d67dd354640bf443ed0445e6a83afd06a5729f0750b3744d633b3f1" @("x64\vulkan_lvp.dll", "x64\lvp_icd.x86_64.json")
# Khronos' Vulkan loader (Apache-2.0), as Silk.NET builds it: Khronos has no ready-made file, and only card drivers bring one
Get-Part "loader.zip" "https://api.nuget.org/v3-flatcontainer/silk.net.vulkan.loader.native/2025.9.12/silk.net.vulkan.loader.native.2025.9.12.nupkg" `
    "33811c05ab0bcba632ad38abba459b0d72d6e58859342e0782d011863dde07d1" @("runtimes\win-x64\native\vulkan-1.dll")

# The loader ignores VK_DRIVER_FILES in a program with admin rights, and everything here has them: hence the registry.
$drivers = "HKLM:\SOFTWARE\Khronos\Vulkan\Drivers"
New-Item -Path $drivers -Force | Out-Null
New-ItemProperty -Path $drivers -Name "$to\lvp_icd.x86_64.json" -Value 0 -PropertyType DWord -Force | Out-Null
$to >> $env:GITHUB_PATH
Get-ChildItem $to | Format-Table Name, Length
# the slowest of these machines take several times as long as the others: so a log says which it was
(Get-CimInstance Win32_Processor).Name
