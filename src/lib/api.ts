// Typisierte Wrapper um die Tauri-Befehle aus src-tauri/src/lib.rs.
import { invoke } from '@tauri-apps/api/core';

export interface FfmpegInfo {
  avutilVersion: string;
  avcodecVersion: string;
  avformatVersion: string;
  license: string;
  encoders: string[];
}

export const ffmpegInfo = () => invoke<FfmpegInfo>('ffmpeg_info');
