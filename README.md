<div align="center">

<img src=".github/images/banner.png" width="100%" alt="MEW: Minecraft Bedrock texture packs, made easy">

<br>

[![Latest release](https://img.shields.io/github/v/release/MewishMC/mew?style=for-the-badge&label=release&color=e879a8&labelColor=5b2145)](https://github.com/MewishMC/mew/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/MewishMC/mew/total?style=for-the-badge&color=b995ee&labelColor=5b2145)](https://github.com/MewishMC/mew/releases)
[![Discord](https://img.shields.io/badge/discord-join-7ed9c3?style=for-the-badge&labelColor=5b2145&logo=discord&logoColor=white)](https://discord.gg/nv9GrqTVM3)

**Convert, preview and customize Minecraft Bedrock texture packs from one desktop app.**

[Download](#download) · [Features](#features) · [Screenshots](#screenshots) · [Build from source](#build-from-source)

<picture>
  <source media="(prefers-color-scheme: light)" srcset=".github/images/home-light.png">
  <img src=".github/images/home-dark.png" width="85%" alt="The MEW home page">
</picture>

</div>

## Download

Grab `mew.exe` from the [latest release](https://github.com/MewishMC/mew/releases/latest). MEW runs on Windows.

## Features

| | Tool | What it does |
| :---: | --- | --- |
| <img src=".github/images/icons/porter.png" width="48" alt=""> | **Pack Porter** | Convert Java packs (`.zip` / `.rar`) to Bedrock `.mcpack` files, or Bedrock packs to Java 1.8.9 through 1.21.11. Drop a file or paste a MediaFire, Google Drive, MEGA or Modrinth link |
| <img src=".github/images/icons/multi.png" width="48" alt=""> | **Multi-Pack Porter** | Batch convert whole folders at once, including MediaFire, Google Drive and MEGA folder links |
| <img src=".github/images/icons/recolor.png" width="48" alt=""> | **Pack Editor** | Recolor textures with hue, saturation and brightness sliders, or paint on them directly |
| <img src=".github/images/icons/sky.png" width="48" alt=""> | **Sky Converter** | Turn any 360° sky image into a working Bedrock sky, or port a Java sky directly |
| <img src=".github/images/icons/anim.png" width="48" alt=""> | **Animated Inventory** | Convert a `.gif` into an animated inventory for Bedrock |
| <img src=".github/images/icons/viewer.png" width="48" alt=""> | **Pack Viewer** | Preview armor, tools, items and skies in 3D without launching Minecraft |
| <img src=".github/images/icons/check.png" width="48" alt=""> | **Pack Check** | Drop a Bedrock pack to see why it is not loading, and fix what can be fixed |
| <img src=".github/images/icons/import.png" width="48" alt=""> | **Auto-import** | Put ported packs straight into Minecraft's resource packs folder |
| <img src=".github/images/icons/discord.png" width="48" alt=""> | **Discord Rich Presence** | Show your current activity on Discord |

## Screenshots

| Pack Porter | Sky Converter |
| :---: | :---: |
| <img src=".github/images/pack-porter.png" alt="Pack Porter page"> | <img src=".github/images/sky-converter.png" alt="Sky Converter page"> |
| **Animated Inventory** | **Appearance** |
| <img src=".github/images/animated-inventory.png" alt="Animated Inventory page"> | <img src=".github/images/appearance.png" alt="Appearance page with theme and accent colour settings"> |

## Build from source

<details>
<summary><b>Show the steps</b></summary>

<br>

### Prerequisites

- [Go](https://go.dev/dl/) 1.26+
- [Node.js](https://nodejs.org/) 20+
- [Wails CLI](https://wails.io/docs/gettingstarted/installation) v2.13

### Build

```bash
# Install frontend dependencies
cd frontend && npm install && cd ..

# Build
wails build
```

The executable will be at `build/bin/mew.exe`.

### Development

```bash
wails dev
```

</details>

## Tech stack

- **Backend:** Go
- **Frontend:** Vue 3 + Vite
- **Framework:** [Wails](https://wails.io/) v2
- **Porting engine:** [SwimPorter](https://github.com/SIsilicon/SwimPorter)

## Contact

Come say hi on [Discord](https://discord.gg/nv9GrqTVM3), or [donate](https://www.paypal.me/spotters1) if MEW saved you some time.
