// Constant bitrates an MP3 can have, in kbit/s
const CONSTANT = [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160, 192, 224, 256, 320]

/**
 * MP3 with a variable bitrate? Browsers only guess where they are after seeking in one, each
 * in its own way, so listeners would hear different spots while all reporting the same time.
 * ABS tells the average bitrate, which is practically never one of the constant ones.
 */
export function isVbrMp3(track) {
  return track.codec === 'mp3' && track.bitRate > 0 && !CONSTANT.includes(track.bitRate / 1000)
}
