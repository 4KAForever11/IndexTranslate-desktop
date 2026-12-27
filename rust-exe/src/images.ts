export async function encode(file: Blob) {
  const pic = await createImageBitmap(file)
  const canvas = document.createElement('canvas')
  const ratio = Math.min(1, 2048 / Math.max(pic.width, pic.height))
  canvas.width = Math.max(1, Math.round(pic.width * ratio))
  canvas.height = Math.max(1, Math.round(pic.height * ratio))
  const ctx = canvas.getContext('2d')!
  ctx.fillStyle = 'white'
  ctx.fillRect(0, 0, canvas.width, canvas.height)
  ctx.drawImage(pic, 0, 0, canvas.width, canvas.height)
  pic.close()
  let encoded = canvas.toDataURL('image/png')
  for (const quality of [0.92, 0.82, 0.72]) {
    if (encoded.length * 0.75 <= 4194304) break
    encoded = canvas.toDataURL('image/jpeg', quality)
  }
  if (encoded.length * 0.75 > 4194304) throw new Error('图片太大')
  return encoded
}
export async function thumbnail(data: string) {
  if (!data) return ''
  const img = new Image()
  img.src = data
  await img.decode()
  const c = document.createElement('canvas')
  const scale = Math.min(320 / Math.max(img.width, img.height), 1)
  c.width = Math.max(1, Math.round(img.width * scale))
  c.height = Math.max(1, Math.round(img.height * scale))
  c.getContext('2d')!.drawImage(img, 0, 0, c.width, c.height)
  return c.toDataURL('image/jpeg', 0.85)
}
