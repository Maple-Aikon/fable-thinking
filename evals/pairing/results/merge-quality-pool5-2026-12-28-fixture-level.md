<!-- pool5-fixture-level: raw=raw.jsonl sha256=32f8b75236164a0f1a694ab382e11c5b8aa811ddd325290ff39d6534b6d1ea59 cells=144 fixtures=8 dupes=0 -->

#### Tầng suy luận theo fixture (n = 8) — đơn vị độc lập thật sự

Mỗi arm có 24 cell, nhưng chỉ có **8 fixture độc lập**; ba repeat của một fixture là ba lần lặp **cùng một case**, nên gộp chúng thành n = 24 là **giả-lặp (pseudo-replication)** — nó làm n trông lớn hơn và CI trông hẹp hơn bằng chứng cho phép. Ở tầng này, repeat được **trung bình trong fixture** trước, rồi lấy hiệu ∆ theo fixture. Test dấu trên 8 cặp chỉ có thể xuống tới p = 0,0078 khi **8/8 cùng hưỡng** ⇒ chỉ hiệu ứng **lớn và nhất quán theo từng fixture** mới sống sót.

Kết quả tầng cell (n = 24) vẫn được giữ và in ở §3.2f.12.1, nhưng **kết luận được đọc từ tầng này**; hai tầng phải cùng hướng thì mới gọi là tác động.

| So sánh | Δ trung bình theo fixture | CI 95% | n fixture | fixture nghiêng A / B | p thô | sign p (Holm, n=8) |
|---|---|---|---|---|---|---|
| `w2_vs_w4_obj` (w2-obj − w4-obj) | **6.75** | [0.49, 13.01] | 8 | 7 / 1 | 0,0703 | 0,6328 |
| `w3_vs_w4_obj` (w3-obj − w4-obj) | **6.54** | [-4.49, 17.57] | 8 | 5 / 3 | 0,7266 | 1,0000 |
| `w2_vs_w3_obj` (w2-obj − w3-obj) | **0.21** | [-5.69, 6.11] | 8 | 4 / 4 | 1,0000 | 1,0000 |
| `w2_vs_w4_noobj` (w2-noobj − w4-noobj) | **-0.04** | [-10.63, 10.55] | 8 | 5 / 3 | 0,7266 | 1,0000 |
| `w3_vs_w4_noobj` (w3-noobj − w4-noobj) | **2.42** | [-6.75, 11.58] | 8 | 4 / 4 | 1,0000 | 1,0000 |
| `w2_vs_w3_noobj` (w2-noobj − w3-noobj) | **-2.46** | [-18.17, 13.25] | 8 | 4 / 4 | 1,0000 | 1,0000 |
| `obj_vs_noobj_w2` (w2-noobj − w2-obj) | **-7.00** | [-17.06, 3.06] | 8 | 3 / 5 | 0,7266 | 1,0000 |
| `obj_vs_noobj_w3` (w3-noobj − w3-obj) | **-4.33** | [-17.98, 9.31] | 8 | 2 / 6 | 0,2891 | 1,0000 |
| `obj_vs_noobj_w4` (w4-noobj − w4-obj) | **-0.21** | [-10.95, 10.54] | 8 | 5 / 3 | 0,7266 | 1,0000 |

**Ngưỡng Holm ở tầng n = 8:** ngưỡng đầu tiên 0,05/9 ≈ 0,0056; và ngay cả khi không hiệu chỉnh, p nhỏ nhất mà sign test trên 8 cặp có thể cho là 0,0078 ⇒ một cặp chỉ đạt mức ý nghĩa khi **8/8 fixture cùng hướng** (hoặc 7/8 với Holm). Đó chính là hình thức định nghĩa của “hiệu ứng lớn, nhất quán theo từng fixture”.

**Chi tiết từng fixture cho 4 so sánh chính** (Δ = A − B; âm = arm A thấp hơn):

- `w2_vs_w4_obj` (w2-obj − w4-obj):
  - `0`: A = 84.33 (n=3), B = 82.00 (n=3), Δ = **+2.33**
  - `1`: A = 65.67 (n=3), B = 53.00 (n=3), Δ = **+12.67**
  - `2`: A = 58.33 (n=3), B = 56.33 (n=3), Δ = **+2.00**
  - `3`: A = 59.67 (n=3), B = 34.33 (n=3), Δ = **+25.33**
  - `4`: A = 53.67 (n=3), B = 57.00 (n=3), Δ = **-3.33**
  - `5`: A = 67.00 (n=3), B = 64.00 (n=3), Δ = **+3.00**
  - `6`: A = 66.00 (n=3), B = 56.00 (n=3), Δ = **+10.00**
  - `7`: A = 61.33 (n=3), B = 59.33 (n=3), Δ = **+2.00**

- `w3_vs_w4_obj` (w3-obj − w4-obj):
  - `0`: A = 70.33 (n=3), B = 82.00 (n=3), Δ = **-11.67**
  - `1`: A = 73.33 (n=3), B = 53.00 (n=3), Δ = **+20.33**
  - `2`: A = 50.67 (n=3), B = 56.33 (n=3), Δ = **-5.67**
  - `3`: A = 67.00 (n=3), B = 34.33 (n=3), Δ = **+32.67**
  - `4`: A = 46.33 (n=3), B = 57.00 (n=3), Δ = **-10.67**
  - `5`: A = 74.33 (n=3), B = 64.00 (n=3), Δ = **+10.33**
  - `6`: A = 71.67 (n=3), B = 56.00 (n=3), Δ = **+15.67**
  - `7`: A = 60.67 (n=3), B = 59.33 (n=3), Δ = **+1.33**

- `w2_vs_w4_noobj` (w2-noobj − w4-noobj):
  - `0`: A = 76.67 (n=3), B = 55.00 (n=3), Δ = **+21.67**
  - `1`: A = 46.00 (n=3), B = 45.33 (n=3), Δ = **+0.67**
  - `2`: A = 53.33 (n=3), B = 69.00 (n=3), Δ = **-15.67**
  - `3`: A = 66.33 (n=3), B = 53.33 (n=3), Δ = **+13.00**
  - `4`: A = 17.33 (n=3), B = 42.33 (n=3), Δ = **-25.00**
  - `5`: A = 69.33 (n=3), B = 76.33 (n=3), Δ = **-7.00**
  - `6`: A = 64.67 (n=3), B = 57.33 (n=3), Δ = **+7.33**
  - `7`: A = 66.33 (n=3), B = 61.67 (n=3), Δ = **+4.67**

- `w3_vs_w4_noobj` (w3-noobj − w4-noobj):
  - `0`: A = 50.67 (n=3), B = 55.00 (n=3), Δ = **-4.33**
  - `1`: A = 55.33 (n=3), B = 45.33 (n=3), Δ = **+10.00**
  - `2`: A = 89.00 (n=3), B = 69.00 (n=3), Δ = **+20.00**
  - `3`: A = 51.00 (n=3), B = 53.33 (n=3), Δ = **-2.33**
  - `4`: A = 49.67 (n=3), B = 42.33 (n=3), Δ = **+7.33**
  - `5`: A = 54.00 (n=3), B = 76.33 (n=3), Δ = **-22.33**
  - `6`: A = 71.00 (n=3), B = 57.33 (n=3), Δ = **+13.67**
  - `7`: A = 59.00 (n=3), B = 61.67 (n=3), Δ = **-2.67**

**Giới hạn (m6) — thứ tự arm cố định trong từng lượt, backend judge xoay vòng ⇒ không tách được alias arm↔backend.**

Harness chạy arm theo thứ tự **xoay vòng theo repeat** (`order = arms[repeat % n:] + arms[:repeat % n]`), nên mỗi arm đứng ở vị trí khác nhau giữa 3 repeat ⇒ nếu backend judge xoay vòng theo vị trí (round-robin) thì mỗi arm vẫn gặp nhiều backend khác nhau. **Nhưng** backend **không được ghi theo từng cell** (harness chỉ lưu `judge_model` = alias, không lưu header `x-litellm-model-id`) ⇒ không thể **kiểm chứng** rằng alias arm↔backend không tồn tại. Với n = 8 fixture, hiệu ứng phải lớn và nhất quán mới đủ bù cho điều đó; một phát hiện nhỏ **không** đủ gọi là tác động thật của width.

