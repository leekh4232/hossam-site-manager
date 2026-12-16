#pragma once
// segno.make(text, micro=False) 와 칸 하나까지 같은 QR 무늬를 만듦
#include <QString>
#include <vector>

// 가장자리 여백 없는 모듈 표(행 우선, true 가 검은 칸)
std::vector<std::vector<bool>> qrModules(const QString &text);
