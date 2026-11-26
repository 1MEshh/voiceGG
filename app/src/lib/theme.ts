import type { ChannelId } from '../types';

export interface ChannelInfo {
  id: ChannelId;
  label: string;
  defaultColor: string;
  description: string;
}

export const CHANNELS: Record<ChannelId, ChannelInfo> = {
  master: {
    id: 'master',
    label: 'MASTER',
    defaultColor: '#E5E7EB',
    description: 'Final headphone output mix with -0.5 dBFS true-peak safety limiter',
  },
  game: {
    id: 'game',
    label: 'GAME',
    defaultColor: '#00E599',
    description: 'Gaming audio, spatial soundstage, and competitive game EQ presets',
  },
  chat: {
    id: 'chat',
    label: 'CHAT',
    defaultColor: '#00B4D8',
    description: 'Voice chat clarity, incoming AI noise suppression, and team comms',
  },
  media: {
    id: 'media',
    label: 'MEDIA',
    defaultColor: '#3B82F6',
    description: 'Music, browser playback, movies, and media EQ profiles',
  },
  aux: {
    id: 'aux',
    label: 'AUX',
    defaultColor: '#94A3B8',
    description: 'System notifications, auxiliary inputs, and secondary streams',
  },
  mic: {
    id: 'mic',
    label: 'MIC',
    defaultColor: '#FF5200',
    description: 'Studio microphone DSP with Deep AI noise cancellation, gate, and compressor',
  },
};

export const DEFAULT_CHANNEL_COLORS: Record<ChannelId, string> = {
  master: '#E5E7EB',
  game: '#00E599',
  chat: '#00B4D8',
  media: '#3B82F6',
  aux: '#94A3B8',
  mic: '#FF5200',
};

export const CHANNEL_COLOR_SWATCHES: string[] = [
  '#E5E7EB',
  '#00E599',
  '#00B4D8',
  '#3B82F6',
  '#94A3B8',
  '#FF5200',
];
