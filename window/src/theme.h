// 창의 색과 모양. 시스템의 밝은·어두운 모드를 따름(hsm/theme.py 와 같음)
#pragma once

class QApplication;

namespace theme {
// 앱 전체에 꾸밈을 입힘. 시스템 모드가 바뀌면 다시 입힘
void apply(QApplication &app);
// dark 로 정해 입힘(화면 대조 도구가 씀)
void restyle(QApplication &app, bool dark);
}
