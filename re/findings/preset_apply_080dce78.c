// ==== FUN_080dce78 @ 080dce78 ====

void FUN_080dce78(int param_1,uint param_2)

{
  int iVar1;
  undefined1 extraout_R1_B;
  undefined1 extraout_R1_B_00;
  undefined4 uVar2;
  undefined4 uVar3;
  undefined4 *puVar4;
  undefined4 *puVar5;
  undefined4 *puVar6;
  int iVar7;
  undefined8 uVar8;
  undefined4 local_80 [16];
  undefined *puStack_40;
  
  if ((param_2 != *(uint *)(param_1 + 0x240)) || (*(char *)(param_1 + 0x334) == '\x01')) {
    DAT_08004234 = 0xc;
    iVar7 = 4;
    puVar6 = (undefined4 *)(param_1 + 0x83c);
    do {
      *puVar6 = 0;
      puVar6[4] = 0;
      if (iVar7 == 0) break;
      iVar7 = iVar7 + -1;
      puVar6 = puVar6 + 1;
    } while (iVar7 != 0);
    iVar1 = FUN_080d54ee(0x3f800000);
    iVar7 = iVar1 + 0x614;
    FUN_11a05e44(&DAT_0800c2c8);
    DAT_0800c964 = 0;
    *(undefined1 *)(param_1 + 0x85c) = 0;
    *(undefined1 *)(param_1 + 0x334) = 0;
    *(undefined4 *)(param_1 + 500) = 0x3dac0831;
    FUN_080c0650(param_1 + 0x3a8,1);
    FUN_080c0650(param_1 + 0x3f4,1);
    FUN_080c0650(param_1 + 0x440,1);
    FUN_080c0650(param_1 + 0x48c,1);
    *(undefined1 *)(param_1 + 0x3f0) = 0;
    *(undefined1 *)(param_1 + 0x43c) = 0;
    *(undefined1 *)(param_1 + 0x488) = 0;
    *(undefined1 *)(param_1 + 0x4d4) = 0;
    FUN_080c1560();
    FUN_080c0eee(iVar7,2);
    FUN_080c0dee(iVar7,0x3f800000);
    FUN_080c0e18(iVar7,0x40a00000);
    FUN_080c0be8(param_1 + 0x570,0x42c80000);
    FUN_080c0c28(param_1 + 0x570,0x42c80000);
    FUN_080c0be8(iVar1 + 0x5a0,0x42c80000);
    FUN_080c0c28(iVar1 + 0x5a0,0x42c80000);
    FUN_080c0be8(iVar1 + 700,0x42c80000);
    FUN_080c0c28(iVar1 + 700,0x42c80000);
    *(undefined1 *)(DAT_080040fc + 0x11) = 0;
    *(undefined1 *)(DAT_08004104 + 0x11) = 0;
    iVar7 = 0xc;
    puVar6 = (undefined4 *)(param_1 + 0x7dc);
    do {
      *puVar6 = 0;
      puVar6[0xc] = 0;
      if (iVar7 == 0) break;
      iVar7 = iVar7 + -1;
      puVar6 = puVar6 + 1;
    } while (iVar7 != 0);
    DAT_08005ea8 = 1;
    FUN_11a06f2e(&DAT_08005e80,0x3f800000);
    DAT_08005ee4 = 1;
    FUN_11a06f2e(&DAT_08005ebc,0x3f800000);
    if ((*(int *)(param_1 + 0x240) < 0x2c) && (0x2b < (int)param_2)) {
      FUN_080d7ca4(param_1,0x10);
      FUN_080db3c2(param_1);
    }
    else if ((0x2b < *(int *)(param_1 + 0x240)) && ((int)param_2 < 0x2c)) {
      FUN_080d7ca4(param_1,0x10);
      FUN_080dc94e(param_1);
    }
    *(uint *)(param_1 + 0x240) = param_2;
    if ((int)param_2 < 0x2c) {
      if (DAT_11900f95 != '\0') {
        DAT_11900f95 = '\0';
        FUN_080d9bde(param_1);
      }
      uVar8 = FUN_04020a70(param_2,4);
      *(undefined8 *)(param_1 + 0x244) = uVar8;
      *(undefined1 *)(param_1 + 0x23d) = 0;
      FUN_080c70ea(&DAT_0800418c,(int)uVar8);
      if ((*(char *)(param_1 + 0xbb5) == '\x01') && (*(char *)(param_1 + 0x58) == '\0')) {
        FUN_080d7be0(&DAT_0800cdbc,0);
      }
      FUN_11a08828(&DAT_0800c480,0);
      FUN_080e0640(param_1 + 0x30c,*(undefined4 *)(param_1 + 0x244),*(undefined4 *)(param_1 + 0x248)
                  );
      FUN_080c66d0(&DAT_0800418c,*(undefined4 *)(param_1 + 0x244),*(undefined4 *)(param_1 + 0x248));
    }
    else {
      FUN_11a08828(&DAT_0800c480,1);
      *(undefined1 *)(param_1 + 0x23d) = 1;
      *(uint *)(param_1 + 0x244) = param_2 >> 2;
      *(uint *)(param_1 + 0x248) = param_2 & 3;
      FUN_080d7ca4(param_1,0x10);
      iVar7 = *(int *)(param_1 + 0x240) + -0x2c;
      iVar1 = param_1 + 0xf00 + iVar7 * 0x348;
      uVar8 = FUN_04020a70(*(undefined4 *)(iVar1 + 0x31c),4);
      uVar2 = (undefined4)((ulonglong)uVar8 >> 0x20);
      if (DAT_11900f95 == '\0') {
        FUN_080dc56e(param_1,iVar7);
      }
      else {
        puVar5 = local_80;
        puVar4 = &DAT_0800d980;
        DAT_11900f95 = '\0';
        puStack_40 = &DAT_0800d620;
        iVar7 = 0xf;
        uVar3 = DAT_0800d980;
        puVar6 = puVar5;
        do {
          puVar4 = puVar4 + 1;
          *puVar6 = uVar3;
          puVar6 = puVar6 + 1;
          uVar3 = *puVar4;
          if (iVar7 == 0) break;
          iVar7 = iVar7 + -1;
        } while (iVar7 != 0);
        *puVar6 = uVar3;
        puVar4 = &DAT_0800d9c8;
        FUN_080d97f4(&DAT_0800cdbc,DAT_0800d978,DAT_0800d97c);
        puStack_40 = &DAT_0800d668;
        iVar7 = 0xf;
        uVar3 = DAT_0800d9c8;
        puVar6 = puVar5;
        do {
          puVar4 = puVar4 + 1;
          *puVar6 = uVar3;
          puVar6 = puVar6 + 1;
          uVar3 = *puVar4;
          if (iVar7 == 0) break;
          iVar7 = iVar7 + -1;
        } while (iVar7 != 0);
        *puVar6 = uVar3;
        puVar4 = &DAT_0800da10;
        FUN_080d97f4(&DAT_0800cdbc,DAT_0800d9c0,DAT_0800d9c4);
        puStack_40 = &DAT_0800d6b0;
        iVar7 = 0xf;
        uVar3 = DAT_0800da10;
        puVar6 = puVar5;
        do {
          puVar4 = puVar4 + 1;
          *puVar6 = uVar3;
          puVar6 = puVar6 + 1;
          uVar3 = *puVar4;
          if (iVar7 == 0) break;
          iVar7 = iVar7 + -1;
        } while (iVar7 != 0);
        *puVar6 = uVar3;
        puVar4 = &DAT_0800da58;
        FUN_080d97f4(&DAT_0800cdbc,DAT_0800da08,DAT_0800da0c);
        puStack_40 = &DAT_0800d6f8;
        iVar7 = 0xf;
        uVar3 = DAT_0800da58;
        puVar6 = puVar5;
        do {
          puVar4 = puVar4 + 1;
          *puVar6 = uVar3;
          puVar6 = puVar6 + 1;
          uVar3 = *puVar4;
          if (iVar7 == 0) break;
          iVar7 = iVar7 + -1;
        } while (iVar7 != 0);
        *puVar6 = uVar3;
        puVar4 = &DAT_0800daa0;
        FUN_080d97f4(&DAT_0800cdbc,DAT_0800da50,DAT_0800da54);
        puStack_40 = &DAT_0800d740;
        iVar7 = 0xf;
        uVar3 = DAT_0800daa0;
        puVar6 = puVar5;
        do {
          puVar4 = puVar4 + 1;
          *puVar6 = uVar3;
          puVar6 = puVar6 + 1;
          uVar3 = *puVar4;
          if (iVar7 == 0) break;
          iVar7 = iVar7 + -1;
        } while (iVar7 != 0);
        *puVar6 = uVar3;
        puVar4 = &DAT_0800dae8;
        FUN_080d97f4(&DAT_0800cdbc,DAT_0800da98,DAT_0800da9c);
        puStack_40 = &DAT_0800d788;
        iVar7 = 0xf;
        uVar3 = DAT_0800dae8;
        puVar6 = puVar5;
        do {
          puVar4 = puVar4 + 1;
          *puVar6 = uVar3;
          puVar6 = puVar6 + 1;
          uVar3 = *puVar4;
          if (iVar7 == 0) break;
          iVar7 = iVar7 + -1;
        } while (iVar7 != 0);
        *puVar6 = uVar3;
        puVar4 = &DAT_0800db30;
        FUN_080d97f4(&DAT_0800cdbc,DAT_0800dae0,DAT_0800dae4);
        puStack_40 = &DAT_0800d7d0;
        iVar7 = 0xf;
        uVar3 = DAT_0800db30;
        puVar6 = puVar5;
        do {
          puVar4 = puVar4 + 1;
          *puVar6 = uVar3;
          puVar6 = puVar6 + 1;
          uVar3 = *puVar4;
          if (iVar7 == 0) break;
          iVar7 = iVar7 + -1;
        } while (iVar7 != 0);
        *puVar6 = uVar3;
        puVar4 = &DAT_0800db78;
        FUN_080d97f4(&DAT_0800cdbc,DAT_0800db28,DAT_0800db2c);
        puStack_40 = &DAT_0800d818;
        iVar7 = 0xf;
        uVar3 = DAT_0800db78;
        puVar6 = puVar5;
        do {
          puVar4 = puVar4 + 1;
          *puVar6 = uVar3;
          puVar6 = puVar6 + 1;
          uVar3 = *puVar4;
          if (iVar7 == 0) break;
          iVar7 = iVar7 + -1;
        } while (iVar7 != 0);
        *puVar6 = uVar3;
        puVar6 = &DAT_0800dbc0;
        FUN_080d97f4(&DAT_0800cdbc,DAT_0800db70,DAT_0800db74);
        puStack_40 = &DAT_0800d880;
        iVar7 = 0xf;
        uVar3 = DAT_0800dbc0;
        do {
          puVar6 = puVar6 + 1;
          *puVar5 = uVar3;
          puVar5 = puVar5 + 1;
          uVar3 = *puVar6;
          if (iVar7 == 0) break;
          iVar7 = iVar7 + -1;
        } while (iVar7 != 0);
        *puVar5 = uVar3;
        FUN_080d97f4(&DAT_0800cdbc,DAT_0800dbb8,DAT_0800dbbc);
        local_80[0] = 5;
        FUN_080d5ae6(&DAT_0800cdbc,0,DAT_0800dc48);
        local_80[0] = 5;
        FUN_080d5ae6(&DAT_0800cdbc,1,DAT_0800dc49);
        local_80[0] = 5;
        FUN_080d5ae6(&DAT_0800cdbc,2,DAT_0800dc4a);
        FUN_080d7d40(&DAT_0800cdbc,&DAT_0800dc50);
        FUN_080db4d0(&DAT_0800cdbc,DAT_0800dc70);
        FUN_080d8040(&DAT_0800cdbc,DAT_0800dc78);
        FUN_080d7f0a(&DAT_0800cdbc,DAT_0800dc74);
        FUN_080d8070(&DAT_0800cdbc,DAT_0800dc84);
        FUN_080d54fe(&DAT_0800cdbc,DAT_0800dc64);
        FUN_080d5554(&DAT_0800cdbc,DAT_0800dc60);
        FUN_080db556(&DAT_0800cdbc,DAT_0800dc5c);
        FUN_080d55aa(&DAT_0800cdbc,DAT_0800dc58);
        FUN_080db5ea(DAT_0800dc68);
        FUN_080dc3b2(&DAT_0800cdbc,DAT_0800dc6c);
        if (DAT_0800dc7c < 8) {
          FUN_080d56aa(&DAT_0800cdbc,(&DAT_0800d860)[DAT_0800dc7c]);
        }
        FUN_080db372(&DAT_0800cdbc,DAT_0800dcb8,1);
        if (DAT_0800dc98 != 0) {
          FUN_080d58e2(&DAT_0800cdbc,DAT_0800dc88);
          FUN_080d7734(&DAT_0800cdbc,2,DAT_0800dc98);
          DAT_0800d0bd = 0xfd;
          FUN_080da472(&DAT_0800cdbc,DAT_0800dc8c,1);
          FUN_080d6658(&DAT_0800cdbc,DAT_08004100);
        }
        if (DAT_0800dc9c == '\x01') {
          FUN_080d7ca4(&DAT_0800cdbc,0x10);
          FUN_080c72e6(&DAT_0800418c);
          FUN_11a08848(&DAT_0800c480,DAT_0800dca4);
          DAT_0800c7b0 = f_to_40bit(DAT_0800dcac);
          DAT_0800c7a8 = DAT_0800dca8;
          DAT_0800c7b4 = extraout_R1_B;
          DAT_0800c7b8 = f_to_40bit(DAT_0800dcb0);
          DAT_0800c7bc = extraout_R1_B_00;
          FUN_11a085f0(&DAT_0800c480,1);
          if ((((DAT_0800dc9c == '\x01') && (DAT_0800dca8 != 0)) && (DAT_0800dc53 == '\x01')) &&
             ((DAT_0800dc50 == '\x01' && (DAT_0800d160 == 1)))) {
            FUN_080d7734(&DAT_0800cdbc,2);
          }
        }
        else {
          FUN_11a085f0(&DAT_0800c480,0);
          FUN_11a08a0e(&DAT_0800c480,0x15);
          FUN_080c72e6(&DAT_0800418c);
        }
        if (DAT_0800dca4 == '\0') {
          FUN_11a08848(&DAT_0800c480,0);
        }
        DAT_0800c7d0 = DAT_0800dca0;
        FUN_11a088f4(&DAT_0800c480,0,0);
        FUN_080d9bde(&DAT_0800cdbc);
      }
      if ((*(char *)(param_1 + 0xbb5) == '\x01') && (*(char *)(param_1 + 0x58) == '\0')) {
        iVar7 = 0xc;
        do {
          FUN_080bb59a(&DAT_08006450,0);
          iVar7 = iVar7 + -1;
        } while (iVar7 != 0);
      }
      if (*(int *)(iVar1 + 800) == 0xfd) {
        FUN_080c727e(&DAT_0800418c,0xd);
        FUN_080e0640(param_1 + 0x30c,0xfd,uVar2);
        FUN_080c66d0(&DAT_0800418c,*(undefined4 *)(param_1 + 0x244),*(undefined4 *)(param_1 + 0x248)
                    );
      }
      else {
        FUN_080c727e(&DAT_0800418c,(int)uVar8);
        FUN_080e0640(param_1 + 0x30c,(int)uVar8,uVar2);
        FUN_080c66d0(&DAT_0800418c,*(undefined4 *)(param_1 + 0x244),*(undefined4 *)(param_1 + 0x248)
                    );
      }
    }
  }
  if ((((*(char *)(param_1 + 0x6b8) == '\x01') && (*(char *)(param_1 + 0x234) == '\x01')) &&
      (DAT_0800c7a1 == '\x01')) && (*(int *)(param_1 + 0x3a4) == 1)) {
    FUN_080d7734(param_1,2,DAT_0800c7a8);
  }
  return;
}



