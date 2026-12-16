// 창을 닫으면 이벤트 루프가 끝나는지 봄(main.cpp 와 같은 앱 설정으로 실제 Window 를 띄우고 close() 를 부름)
// 쓰는 법: QT_QPA_PLATFORM=offscreen HSM_DATA_DIR=<격리 데이터> HSM_EXE=/usr/bin/false hsm-window-closecheck
#include <QApplication>
#include <QTimer>

#include <cstdio>
#include <cstdlib>

#include "gui.h"
#include "theme.h"

int main(int argc, char *argv[]) {
    QApplication app(argc, argv);
    app.setApplicationName(TITLE);
    theme::apply(app);
    Window window;
    window.show();
    QTimer::singleShot(1500, &window, [&window] {
        std::printf("close() 부름, 보이는 창 %d개\n", int(QApplication::topLevelWidgets().count()));
        window.close();
    });
    QTimer::singleShot(8000, [] {
        std::printf("실패: 창을 닫고 6초가 지나도 이벤트 루프가 끝나지 않음\n");
        std::fflush(stdout);
        std::_Exit(2);
    });
    int code = app.exec();
    std::printf("통과: 이벤트 루프가 끝남(코드 %d)\n", code);
    std::fflush(stdout);
    std::_Exit(0);
}
