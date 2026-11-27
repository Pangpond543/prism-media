## Prism Player + Prism Studio 1.0.1

### ไทย
**ใหม่ใน Prism Player**
- **การ์ดจบคลิป** — เล่นจบแล้วมีการ์ดกลางภาพ: *เล่นอีกครั้ง* · *ไฟล์ถัดไป* (บอกชื่อไฟล์ถัดไป) · *แก้ไขใน Prism Studio* (เปิดที่ต้นคลิป) กด × เพื่อซ่อนและดูภาพสุดท้าย
- **ไฟล์เสีย / เปิดไม่ได้** — แสดงข้อความค้างไว้ในจอว่าเปิดไฟล์ไหนไม่ได้ พร้อมปุ่ม *ไฟล์ถัดไป* และ *เปิดไฟล์อื่น* (เดิมขึ้นแค่ข้อความสั้น ๆ แล้วหายไปเหลือจอดำ)

**แก้ไข**
- ถ้าโหลดตัวเล่นวิดีโอ (libmpv) ไม่ได้ ตอนนี้แจ้งสาเหตุเสมอ แม้เปิดไฟล์จากการดับเบิลคลิก
- ปุ่มเล่นแสดงไอคอน "เล่น" เมื่อยังไม่มีไฟล์ / ไฟล์เปิดไม่ได้ (เดิมเป็น "หยุดชั่วคราว")
- หน้าข้อมูล (ⓘ): ถ้า GitHub จำกัดจำนวนครั้งตรวจอัปเดต จะบอกตรง ๆ (เดิมบอกว่าเน็ตหลุด); ถ้า repository ยังเป็นแบบส่วนตัวจะบอกว่าอาจเป็น private
- อัปเดตอัตโนมัติ: ถ้าดาวน์โหลดไฟล์อัปเดตไม่สำเร็จ จะหยุดทันทีแทนการพยายามแตกไฟล์ที่เสีย
- Prism Studio: ไฟล์เสียหรือไม่รองรับบอกเป็นภาษาคน, ส่งออกไม่สำเร็จเพราะดิสก์เต็มหรือไม่มีสิทธิ์เขียนบอกวิธีแก้, ขาด ffmpeg/ffprobe บอกให้ติดตั้งใหม่, ข้อความสาเหตุที่ส่งออกไม่สำเร็จไม่หายอีกแล้ว
- สตูดิโอ GIF: กันบันทึกทับไฟล์ต้นฉบับแม้ตัวพิมพ์เล็ก/ใหญ่ต่างกัน

### English
**New in Prism Player**
- **End-of-clip card** — when a clip ends: *Play again* · *Next file* (shows its name) · *Edit in Prism Studio* (opens at the start). × hides it to see the last frame.
- **Broken / unplayable files** — the video area now says which file could not be opened, with *Next file* and *Open another file* (before: a short toast, then a black screen).

**Fixes**
- If the video engine (libmpv) cannot load, the reason is always shown, also when a file was opened by double-click.
- The play button shows "play" when nothing is loaded or a file failed (was "pause").
- Info (ⓘ): GitHub's hourly check limit is reported as such (was "cannot reach GitHub"); a not-found repository mentions it may still be private.
- Updater: a failed download stops right away instead of trying to unpack a broken file.
- Prism Studio: damaged/unsupported files, a full disk, a folder you can't write to and a missing ffmpeg/ffprobe now give plain-language messages; the export error reason is no longer sometimes empty.
- GIF studio: never overwrites the source file, whatever the letter case.
