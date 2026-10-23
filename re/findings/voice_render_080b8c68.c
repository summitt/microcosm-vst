// ==== FUN_080b8c68 @ 080b8c68 ====

/* WARNING: Globals starting with '_' overlap smaller symbols at the same address */

void FUN_080b8c68(undefined4 *param_1,int param_2,int param_3)

{
  undefined1 uVar1;
  int iVar2;
  uint uVar3;
  undefined4 uVar4;
  float fVar5;
  float p0;
  uint uVar6;
  int iVar7;
  uint uVar8;
  undefined *puVar9;
  int iVar10;
  int iVar11;
  bool bVar12;
  
  bVar12 = DAT_11903360 == '\0';
  param_1[0xe4] = 0;
  if ((bVar12) && (iVar2 = FUN_080ef4e0(&DAT_11903360), iVar2 != 0)) {
    _DAT_11903398 = (uint)*(byte *)((int)param_1 + 0x27a);
    FUN_080ef4d8(&DAT_11903360);
  }
  if ((0x180000 < (uint)param_1[0x61]) || (0x180000 < (uint)param_1[0x4e])) {
    param_1[0x61] = 12000;
    param_1[0x4e] = 12000;
  }
  *(undefined1 *)(param_1 + 0x10d) = 0;
  param_1[0x5e] = 0;
  if ((*(char *)(param_1 + 0x7e) == '\x01') && (*(char *)(param_1 + 0x77) == '\0')) {
    iVar2 = f2i(DAT_080065f0);
    uVar4 = FUN_080e2d58(0x4b0,iVar2);
    param_1[0x61] = uVar4;
  }
  if ((*(char *)((int)param_1 + 0x34e) == '\x01') && (*(char *)(param_1 + 0x77) == '\0')) {
    uVar4 = FUN_080e2d58(param_1[0xd4],param_1[0xd5]);
    param_1[0x61] = uVar4;
  }
  if ((*(char *)((int)param_1 + 0x1f9) == '\x01') && (*(char *)(param_1 + 0x77) == '\0')) {
    FUN_080b875e(param_1);
  }
  param_1[0xdd] = param_1[0xdc];
  *(undefined1 *)((int)param_1 + 0x1ed) = *(undefined1 *)((int)param_1 + 0x1ee);
  param_1[0x109] = param_1[0x10a];
  if (*(char *)(param_1 + 0x9e) == '\x01') {
    param_1[0x109] = 0;
  }
  iVar2 = param_1[0xdf];
  param_1[0xe0] = iVar2;
  if (*(char *)((int)param_1 + 0x4dd) == '\0') {
    switch(iVar2) {
    case 0:
      param_1[0x114] = PTR_DAT_11b00c98;
      *(char *)(param_1 + 0x115) = (char)DAT_11b00c9c;
      iVar2 = 0;
      break;
    case 1:
      param_1[0x114] = DAT_11b00ca8;
      *(char *)(param_1 + 0x115) = (char)DAT_11b00cac;
      break;
    case 2:
      param_1[0x114] = DAT_11b00cb0;
      *(char *)(param_1 + 0x115) = (char)DAT_11b00cb4;
      break;
    case 3:
      param_1[0x114] = DAT_11b00ca0;
      *(char *)(param_1 + 0x115) = (char)DAT_11b00ca4;
    }
  }
  else {
    iVar2 = 4;
    param_1[0xe0] = 4;
  }
  if ((iVar2 == 2) && (uVar3 = param_1[0x61], uVar3 < 0x2580)) {
    do {
      iVar2 = 0;
      do {
        uVar3 = uVar3 << 1;
        if (0x257f < uVar3) {
          param_1[0x61] = uVar3;
          goto LAB_080b8d74;
        }
      } while ((iVar2 != 0) && (iVar2 = iVar2 + -1, iVar2 != 0));
    } while( true );
  }
LAB_080b8d74:
  if ((param_1[0xe0] == 1) && (uVar3 = param_1[0x61], uVar3 < 0x12c0)) {
    do {
      iVar2 = 0;
      do {
        uVar3 = uVar3 << 1;
        if (0x12bf < uVar3) {
          param_1[0x61] = uVar3;
          goto LAB_080b8d98;
        }
      } while ((iVar2 != 0) && (iVar2 = iVar2 + -1, iVar2 != 0));
    } while( true );
  }
LAB_080b8d98:
  if (*(char *)(param_1 + 0x137) == '\0') {
    param_1[0x16d] = 0x7fffffff;
  }
  puVar9 = (undefined *)param_1[0x114];
  iVar7 = (int)*(char *)(param_1 + 0x115);
  iVar2 = (DAT_11b00cbc - iVar7) * (uint)!SBORROW4(DAT_11b00cbc,iVar7) +
          ((DAT_11b00cbc < 0) + 0x7fffffff) * (uint)SBORROW4(DAT_11b00cbc,iVar7);
  if (PTR_DAT_11b00cb8 < puVar9 && iVar2 == 0 || iVar2 < 0) {
    param_1[0x16d] = DAT_1190331c;
  }
  else {
    iVar2 = (iVar7 - DAT_11b00cc4) * (uint)!SBORROW4(iVar7,DAT_11b00cc4) +
            ((iVar7 < 0) + 0x7fffffff) * (uint)SBORROW4(iVar7,DAT_11b00cc4);
    if (puVar9 < PTR_DAT_11b00cc0 && iVar2 == 0 || iVar2 < 0) {
      param_1[0x16d] = puVar9;
    }
  }
  uVar3 = param_1[0x61];
  if (uVar3 == param_1[0x4e]) {
    if (param_3 != 0) {
      param_1[0x7c] = 0;
      param_1[0x55] = 0;
      *(undefined1 *)(param_1 + 0x56) = 0;
      param_1[0x4f] = 0;
      param_1[0x50] = 0;
    }
  }
  else {
    param_1[0x4e] = uVar3;
    param_1[0x4f] = 0;
    param_1[0x50] = 0;
    param_1[0x55] = 0;
    *(undefined1 *)(param_1 + 0x56) = 0;
    param_1[0xc5] = uVar3 - 400;
    param_1[199] = uVar3 - 200;
    param_1[0x62] = uVar3 >> 1;
    param_1[0xc4] = 400;
    param_1[0xc6] = 200;
    if (param_1[0x81] == 0) {
      uVar8 = (uint)*(byte *)((int)param_1 + 0x1ed);
      uVar6 = (uint)*(byte *)((int)param_1 + 0x27a);
      uVar3 = 0;
      if ((uVar8 != 0) && (uVar3 = uVar6, uVar8 <= uVar6)) {
        uVar3 = uVar6 - uVar8;
      }
      param_1[0x7c] = uVar3;
    }
    param_1[0xe7] = 0;
  }
  if (*(char *)(param_1 + 0x7b) == '\x01') {
    uVar1 = FUN_080e2d58(0,*(undefined1 *)((int)param_1 + 0x1ee));
    *(undefined1 *)((int)param_1 + 0x1ed) = uVar1;
  }
  if (param_1[0x73] != param_1[0x72]) {
    param_1[0x72] = param_1[0x73];
  }
  uVar3 = param_1[0x76];
  if (uVar3 < 5) {
    if (uVar3 == 3) {
      uVar4 = FUN_080e2d58(300,param_1[0x73]);
      param_1[0x72] = uVar4;
    }
  }
  else if (uVar3 == 5) {
    fVar5 = (float)FUN_080b7ade(&DAT_08006450,param_1[0x74]);
    iVar2 = f2i_b(fVar5);
    iVar2 = iVar2 * param_1[0x75];
    param_1[0x72] = (uint)(iVar2 < 300) * 300 + (uint)(299 < iVar2) * iVar2;
  }
  else if (uVar3 == 6) {
    fVar5 = (float)FUN_080b7ade(&DAT_08006450,param_1[0x74]);
    iVar2 = FUN_080e2d58(0,param_1[0x75]);
    iVar7 = f2i_b(fVar5);
    iVar7 = iVar7 * iVar2;
    param_1[0x72] = (uint)(iVar7 < 300) * 300 + (uint)(299 < iVar7) * iVar7;
  }
  if ((*(char *)((int)param_1 + 0x1dd) != *(char *)(param_1 + 0x77)) ||
     (DAT_11b00968 < DAT_08006638)) {
    *(char *)(param_1 + 0x77) = *(char *)((int)param_1 + 0x1dd);
    param_1[0x78] = param_2;
    param_1[0x79] = 0;
    param_1[9] = param_1[0x4e];
    param_1[0x7a] = param_1[0x69];
  }
  param_1[0x17] = 0;
  param_1[0xe7] = 0;
  FUN_080b8ade(param_1);
  iVar2 = param_1[0x81];
  switch(iVar2) {
  case 0:
    *(undefined1 *)((int)param_1 + 0x34d) = 1;
    iVar2 = 0;
    break;
  case 1:
    *(char *)((int)param_1 + 0x34d) = (char)iVar2;
    break;
  case 2:
    *(undefined1 *)((int)param_1 + 0x34d) = 1;
    break;
  case 3:
    *(undefined1 *)((int)param_1 + 0x34d) = 1;
  }
  if (iVar2 == 3) {
    param_1[0x9d] = 3;
  }
  else {
    param_1[0x9d] = 1;
    if (*(char *)(param_1 + 0x77) == '\0') {
      param_1[0x70] = 0;
    }
  }
  param_1[0x6c] = 0;
  param_1[2] = 0x10;
  switch(param_1[0xe0]) {
  case 0:
    param_1[1] = 1;
    break;
  case 1:
    param_1[2] = param_1[0x4e];
    param_1[1] = 2;
    break;
  case 2:
    param_1[2] = param_1[0x4e];
    param_1[1] = 4;
    break;
  case 3:
    param_1[1] = 1;
    break;
  case 4:
    iVar7 = (int)*(char *)(param_1 + 0x115);
    iVar2 = (iVar7 - DAT_11b00ccc) * (uint)!SBORROW4(iVar7,DAT_11b00ccc) +
            ((iVar7 < 0) + 0x7fffffff) * (uint)SBORROW4(iVar7,DAT_11b00ccc);
    if ((PTR_DAT_11b00cc8 < (undefined *)param_1[0x114] || iVar2 != 0) && -1 < iVar2) {
      iVar2 = (iVar7 + -1) * (uint)!SBORROW4(iVar7,1) +
              ((iVar7 < 0) + 0x7fffffff) * (uint)SBORROW4(iVar7,1);
      if ((undefined *)param_1[0x114] == (undefined *)0x0 && iVar2 == 0 || iVar2 < 0) {
        param_1[2] = param_1[0x4e];
        param_1[1] = 2;
      }
      else {
        param_1[1] = param_1[0xe0];
        param_1[2] = param_1[0x4e];
      }
    }
    else {
      param_1[1] = 1;
    }
  }
  if (param_1[0xdd] == 0) {
    *param_1 = 1;
  }
  else if (param_1[0xdd] == 1) {
    param_1[2] = param_1[0x4e] + -1;
    *param_1 = 0xffffffff;
  }
  *(undefined1 *)((int)param_1 + 0x435) = 0;
  *(undefined1 *)(param_1 + 0xe6) = 1;
  if (*(char *)(param_1 + 0xcb) == '\x01') {
    if (param_1[0xcd] == 5) {
      iVar2 = param_1[0x6a];
      param_1[0x69] = iVar2;
      if (param_1[0xdd] == 1) {
        iVar7 = DAT_11b00968 - param_1[0x6b];
        iVar10 = param_1[2];
        if (iVar7 < 0) {
          iVar7 = iVar7 + 86400000;
        }
        else if (86399999 < iVar7) {
          iVar7 = iVar7 + -86400000;
        }
        iVar11 = param_1[0x62];
        if (iVar7 < (int)((uint)(iVar10 < iVar11) * iVar11 + (uint)(iVar11 <= iVar10) * iVar10)) {
          param_1[2] = param_1[0x4e] + -1;
        }
        else {
          iVar2 = param_1[0x4e] + -1 + iVar2;
          if (iVar2 < 0) {
            iVar2 = iVar2 + 0x180000;
          }
          else if (0x17ffff < iVar2) {
            iVar2 = iVar2 + -0x180000;
          }
          param_1[0x69] = iVar2;
        }
      }
    }
    else if (((&DAT_0800bf2c)[param_1[0x10e]] == '\x01') && (param_1[0x10e] != 0x473)) {
      *(undefined1 *)((int)param_1 + 0x435) = 1;
      iVar7 = param_1[0x10e] * 4;
      iVar2 = *(int *)(&DAT_0800bdac + iVar7);
      param_1[0x69] = iVar2;
      param_1[0x10f] = *(undefined4 *)(&DAT_0800beac + iVar7);
      if (*(uint *)(&DAT_0800be2c + iVar7) < (uint)param_1[2]) {
        iVar2 = iVar2 - (param_1[2] - *(uint *)(&DAT_0800be2c + iVar7));
        if (iVar2 < 0) {
          iVar2 = iVar2 + 0x180000;
        }
        else if (0x17ffff < iVar2) {
          iVar2 = iVar2 + -0x180000;
        }
        param_1[0x69] = iVar2;
      }
      else {
        param_1[2] = 0x10;
      }
      if (param_1[0xdd] == 1) {
        iVar2 = DAT_11b00968 - param_1[0x10f];
        if (iVar2 < 0) {
          iVar2 = iVar2 + 86400000;
        }
        else if (86399999 < iVar2) {
          iVar2 = iVar2 + -86400000;
        }
        iVar7 = param_1[2];
        iVar10 = param_1[0x62];
        if (iVar2 < (int)((uint)(iVar7 < iVar10) * iVar10 + (uint)(iVar10 <= iVar7) * iVar7)) {
          param_1[2] = param_1[0x4e] + -1;
        }
        else {
          iVar2 = param_1[0x4e] + -1 + param_1[0x69];
          if (iVar2 < 0) {
            iVar2 = iVar2 + 0x180000;
          }
          else if (0x17ffff < iVar2) {
            iVar2 = iVar2 + -0x180000;
          }
          param_1[0x69] = iVar2;
        }
      }
      param_1[0xce] = param_1[0x10e];
      iVar2 = param_1[0x69];
    }
    else {
      param_1[0x69] = param_2;
      param_1[2] = 0x10;
      param_1[0x72] = param_1[0x4e] + param_1[0x72];
      iVar2 = param_2;
    }
  }
  else {
    iVar2 = param_1[0x69];
    if (param_3 != 0) {
      param_1[0x69] = param_2;
      param_1[2] = 0x10;
      iVar2 = param_2;
    }
  }
  param_1[0x67] = iVar2;
  if (*(char *)(param_1 + 0x77) == '\x01') {
    if (DAT_11b00968 < DAT_08006638) {
      param_1[0x7a] = param_1[0x69];
    }
    else if ((*(char *)((int)param_1 + 0x435) == '\0') || (*(char *)(param_1 + 0xcb) == '\0')) {
      param_1[0x69] = param_1[0x7a];
      param_1[0x67] = param_1[0x7a];
    }
  }
  uVar3 = param_1[0x72];
  if (0x17fff0 < uVar3) {
    param_1[0x72] = 0x17fff0;
    uVar3 = 0x17fff0;
  }
  iVar2 = (param_1[0x69] - param_1[2]) - uVar3;
  if (iVar2 < 0) {
    iVar2 = iVar2 + 0x180000;
  }
  else if (0x17ffff < iVar2) {
    iVar2 = iVar2 + -0x180000;
  }
  param_1[0x3e] = iVar2;
  fVar5 = i2f(param_1[0x4e]);
  p0 = u2f(*(byte *)((int)param_1 + 0x1ed) + 1);
  fVar5 = f_mul(p0,fVar5);
  fVar5 = f_div(1.0,fVar5);
  iVar2 = f_to_fr32(fVar5);
  param_1[0x40] = 0;
  param_1[0x3f] = iVar2;
  param_1[0x9f] = DAT_11b00968;
  return;
}



