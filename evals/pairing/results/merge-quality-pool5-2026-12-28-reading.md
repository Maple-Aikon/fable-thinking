##### Cách đọc các con số

*(sinh tự động bởi `evals/pairing/render_pool5_section.py` và `render_pool5_conclusion.py` từ file raw; không số nào gõ tay)*

**Cỡ mẫu:** 144 cell đo được (file raw: 144 dòng, 0 dòng trùng đã gộp), 6 arm × 8 fixture × 3 repeat.

**Utility trung bình theo arm** (contract §3.2f.7: không có câu trả lời ⇒ utility = 0, không loại khỏi mẫu; cell mất transport = lost measurement, **không** biến thành 0):

- `w2-obj`: utility **64.50** [58.35, 70.65] (n = 24), 0 cell không có câu trả lời

- `w3-obj`: utility **64.29** [55.82, 72.76] (n = 24), 0 cell không có câu trả lời

- `w4-obj`: utility **57.75** [50.08, 65.42] (n = 24), 0 cell không có câu trả lời

- `w2-noobj`: utility **57.50** [47.76, 67.24] (n = 24), 0 cell không có câu trả lời

- `w3-noobj`: utility **59.96** [51.55, 68.37] (n = 24), 0 cell không có câu trả lời

- `w4-noobj`: utility **57.54** [48.72, 66.36] (n = 24), 0 cell không có câu trả lời

**Đọc các so sánh theo luật đã chốt trước lô** (ngưỡng Holm đầu tiên với 9 so sánh = 0,05/9 ≈ 0,0056):

*Lưu ý (giới hạn m5):* alias judge xoay vòng backend mỗi request, nên mỗi cell có thể đã được chấm bởi một backend khác nhau. Nhiễu backend là một phần của **độ nhiễu của phép chấm** ⇒ (i) CI phải đủ rộng, (ii) kết luận dựa trên **hiệu ứng lớn và nhất quán theo từng fixture**, không dựa trên p sát ngưỡng, (iii) một phát hiện nhỏ **không** được diễn giải là tác động thật của width.

- `w2_vs_w4_obj` (w2-obj − w4-obj): Δ = **6.75**, **không phát hiện được khác biệt ở n = 24** (không viết là 'bằng nhau'); nhất quán theo fixture: 6 fixture nghiêng về A, 1 nghiêng về B (trên 8 fixture).
- `w3_vs_w4_obj` (w3-obj − w4-obj): Δ = **6.54**, **không phát hiện được khác biệt ở n = 24** (không viết là 'bằng nhau'); nhất quán theo fixture: 5 fixture nghiêng về A, 2 nghiêng về B (trên 8 fixture).
- `w2_vs_w3_obj` (w2-obj − w3-obj): Δ = **0.21**, **không phát hiện được khác biệt ở n = 24** (không viết là 'bằng nhau'); nhất quán theo fixture: 4 fixture nghiêng về A, 3 nghiêng về B (trên 8 fixture).
- `w2_vs_w4_noobj` (w2-noobj − w4-noobj): Δ = **-0.04**, **không phát hiện được khác biệt ở n = 24** (không viết là 'bằng nhau'); nhất quán theo fixture: 5 fixture nghiêng về A, 3 nghiêng về B (trên 8 fixture).
- `w3_vs_w4_noobj` (w3-noobj − w4-noobj): Δ = **2.42**, **không phát hiện được khác biệt ở n = 24** (không viết là 'bằng nhau'); nhất quán theo fixture: 3 fixture nghiêng về A, 4 nghiêng về B (trên 8 fixture).
- `w2_vs_w3_noobj` (w2-noobj − w3-noobj): Δ = **-2.46**, **không phát hiện được khác biệt ở n = 24** (không viết là 'bằng nhau'); nhất quán theo fixture: 5 fixture nghiêng về A, 3 nghiêng về B (trên 8 fixture).
- `obj_vs_noobj_w2` (w2-noobj − w2-obj): Δ = **-7.00**, **không phát hiện được khác biệt ở n = 24** (không viết là 'bằng nhau'); nhất quán theo fixture: 2 fixture nghiêng về A, 6 nghiêng về B (trên 8 fixture).
- `obj_vs_noobj_w3` (w3-noobj − w3-obj): Δ = **-4.33**, **không phát hiện được khác biệt ở n = 24** (không viết là 'bằng nhau'); nhất quán theo fixture: 3 fixture nghiêng về A, 5 nghiêng về B (trên 8 fixture).
- `obj_vs_noobj_w4` (w4-noobj − w4-obj): Δ = **-0.21**, **không phát hiện được khác biệt ở n = 24** (không viết là 'bằng nhau'); nhất quán theo fixture: 4 fixture nghiêng về A, 4 nghiêng về B (trên 8 fixture).

**H1 (chính) — utility khi width giảm.** Câu hỏi là *giảm width có làm câu trả lời merge tốt hơn không?*, nên arm A là width nhỏ hơn và Δ = A − B > 0 là thuận lợi cho việc giảm width:

- `w2_vs_w4_obj`: Δ = **6.75** ⇒ **không phát hiện được khác biệt ở n = 24** (không viết là 'bằng nhau') (p thô 0,2100, Holm 1,0000), nhất quán theo fixture 8:6.
- `w3_vs_w4_obj`: Δ = **6.54** ⇒ **không phát hiện được khác biệt ở n = 24** (không viết là 'bằng nhau') (p thô 0,1338, Holm 1,0000), nhất quán theo fixture 8:5.
- `w2_vs_w4_noobj`: Δ = **-0.04** ⇒ **không phát hiện được khác biệt ở n = 24** (không viết là 'bằng nhau') (p thô 0,8388, Holm 1,0000), nhất quán theo fixture 8:5.
- `w3_vs_w4_noobj`: Δ = **2.42** ⇒ **không phát hiện được khác biệt ở n = 24** (không viết là 'bằng nhau') (p thô 1,0000, Holm 1,0000), nhất quán theo fixture 8:3.

**H2 (availability) — là điều kiện cần, không phải bằng chứng lợi ích.** Trong chính lô này: **0 cell all-killed / 144 cell** (mọi width), vì cấu trúc `prune` luôn còn nguyên liệu cho merge khi shortlist không phủ hết pool (giới hạn m4) — §3.2f.11c đã đo cùng điều đó và cho 0/144. Với pool 5 branch và width ≤ 4 thì all-killed **về mặt cấu trúc không thể xảy ra** ⇒ availability gần 100 % ở mọi arm là **hệ quả của cấu trúc, không phải bằng chứng** cho rằng width 2 giữ được câu trả lời tốt hơn. Sức tải thật của lô nằm ở **H1**.

**H3 (đối chứng, phải bất biến) — objection có làm hỏng chất lượng ở width hẹp không?**

- `obj_vs_noobj_w2`: Δ = **-7.00** ⇒ **không phát hiện được khác biệt ở n = 24** (không viết là 'bằng nhau') (p thô 0,0639, Holm 0,5752); ở width này **không phát hiện được** objection làm hỏng chất lượng — nhưng **hướng của Δ là âm** (Δ = noobj − obj âm ⇒ điểm nghiêng về phía objection tốt hơn), nên đây là *không đủ bằng chứng*, **không** phải bằng chứng objection vô hại.
- `obj_vs_noobj_w3`: Δ = **-4.33** ⇒ **không phát hiện được khác biệt ở n = 24** (không viết là 'bằng nhau') (p thô 0,5413, Holm 1,0000); ở width này **không phát hiện được** objection làm hỏng chất lượng — nhưng **hướng của Δ là âm** (Δ = noobj − obj âm ⇒ điểm nghiêng về phía objection tốt hơn), nên đây là *không đủ bằng chứng*, **không** phải bằng chứng objection vô hại.
- `obj_vs_noobj_w4`: Δ = **-0.21** ⇒ **không phát hiện được khác biệt ở n = 24** (không viết là 'bằng nhau') (p thô 0,8388, Holm 1,0000); ở width này **không phát hiện được** objection làm hỏng chất lượng — nhưng **hướng của Δ là âm** (Δ = noobj − obj âm ⇒ điểm nghiêng về phía objection tốt hơn), nên đây là *không đủ bằng chứng*, **không** phải bằng chứng objection vô hại.

**Kết luận production (đọc theo luật đã chốt trước lô):**

- **Width production KHÔNG đổi.** Kết luận này giữ nguyên, và lý do phải nói đúng: lô này cho biết đủ hay không đủ để *giảm* width, chứ không phải đã chứng minh giảm width không giúp.
- Giới hạn (m4) giữ nguyên và là giới hạn **cơ chế**: width **không** đổi số branch mà merge nhận (`prune` lấy `keep` = 2 branch đầu tiên chưa bị giết, quét toàn bộ danh sách score). Lô này đo **tầng chất lượng đỏ-team** — branch nào bị giết và nội dung objection đưa vào prompt merge — chứ không đo 'merge thấy ít nguyên liệu hơn'.
- Giới hạn (m5): judge là **alias** xoay vòng backend mỗi request ⇒ "cùng model" ở đây là "cùng alias", và độ nhiễu backend là một phần của độ nhiễu phép chấm. Vì vậy mức nền rubric **không** so sánh được giữa các lô có judge khác nhau, và một phát hiện nhỏ không đủ để gọi là tác động thật của width.
- Giới hạn (m2): mọi so sánh ở trên nằm **trong lô này**; không đối chiếu với lô pool-4. Giới hạn (m3): fixture 5 branch là xấp xỉ của pool production, không phải branch thật.
- Không tuyên bố hiệu quả tổng quát: đây là 8 fixture tổng hợp, một model merge, một model judge.
